#!/usr/bin/env python3
"""Deterministic release archive builder, standalone verifier, and build-input recorder."""

from __future__ import annotations

import argparse
import datetime
import gzip
import hashlib
import io
import json
import os
import platform
import re
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
import zlib
from pathlib import Path

BUNDLED_REPO_FILES: tuple[str, ...] = (
    "CHANGELOG.md",
    "CONTRIBUTING.md",
    "LICENSE",
    "README.en.md",
    "README.md",
    "SECURITY.md",
    "THIRD_PARTY_NOTICES.md",
    "deny.toml",
    "docs/COMPATIBILITY.md",
    "docs/ENCODING.md",
    "docs/INSTALL.en.md",
    "docs/INSTALL.md",
    "docs/OFFICIAL_API_TERMS.md",
    "docs/WRITING_GUIDE.md",
)

CLEARED_SECRET_ENV_VARS: tuple[str, ...] = (
    "EGROUP_API_KEY",
    "DATA_GO_KR_API_KEY",
    "DART_API_KEY",
    "OPENDART_API_KEY",
    "EGROUP_CACHE_DIR",
    "EGROUP_TEST_FTC_BASE_URL",
    "EGROUP_TEST_OPENDART_BASE_URL",
    "RUST_LOG",
)

ZIP_EPOCH_MIN_UTC = 315532800  # 1980-01-01T00:00:00Z


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def normalize_zip_date_time(epoch_seconds: int) -> tuple[int, int, int, int, int, int]:
    clamped = max(int(epoch_seconds), ZIP_EPOCH_MIN_UTC)
    dt = datetime.datetime.fromtimestamp(clamped, tz=datetime.timezone.utc)
    even_second = dt.second - (dt.second % 2)
    return (dt.year, dt.month, dt.day, dt.hour, dt.minute, even_second)


def executable_name_for_target(target: str) -> str:
    return "korea-egroup-mcp.exe" if "windows" in target.lower() else "korea-egroup-mcp"


def stage_release_tree(
    repo_root: Path,
    bin_path: Path,
    exe_name: str,
    stage_stem_dir: Path,
) -> list[str]:
    if stage_stem_dir.exists():
        shutil.rmtree(stage_stem_dir)
    stage_stem_dir.mkdir(parents=True, exist_ok=True)

    staged_rel_paths: list[str] = []

    dst_exe = stage_stem_dir / exe_name
    shutil.copy2(bin_path, dst_exe)
    if os.name != "nt":
        os.chmod(dst_exe, 0o755)
    staged_rel_paths.append(exe_name)

    for rel_posix in BUNDLED_REPO_FILES:
        src = repo_root / Path(rel_posix)
        if not src.is_file():
            raise FileNotFoundError(f"missing required repository file for archive: {rel_posix}")
        dst = stage_stem_dir / Path(rel_posix)
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)
        if os.name != "nt":
            os.chmod(dst, 0o644)
        staged_rel_paths.append(rel_posix)

    return sorted(staged_rel_paths, key=lambda s: s.encode("utf-8"))


def collect_sorted_stage_entries(stage_stem_dir: Path, stem: str) -> list[tuple[str, Path, bool]]:
    """Return (arcname_posix, fs_path, is_dir) sorted strictly by UTF-8 POSIX path bytes."""
    entries: list[tuple[str, Path, bool]] = [(stem, stage_stem_dir, True)]
    for root, dirs, files in os.walk(stage_stem_dir):
        root_path = Path(root)
        rel_root = root_path.relative_to(stage_stem_dir).as_posix()
        for d in dirs:
            d_path = root_path / d
            rel_posix = d if rel_root == "." else f"{rel_root}/{d}"
            entries.append((f"{stem}/{rel_posix}", d_path, True))
        for f in files:
            f_path = root_path / f
            rel_posix = f if rel_root == "." else f"{rel_root}/{f}"
            entries.append((f"{stem}/{rel_posix}", f_path, False))
    entries.sort(key=lambda item: item[0].encode("utf-8"))
    return entries


def create_deterministic_tar_gz(
    stage_stem_dir: Path,
    stem: str,
    out_path: Path,
    source_epoch: int,
    exe_name: str,
) -> None:
    entries = collect_sorted_stage_entries(stage_stem_dir, stem)
    epoch_int = int(source_epoch)
    exe_arcname = f"{stem}/{exe_name}"

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with out_path.open("wb") as raw_out:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw_out, compresslevel=9, mtime=0) as gz_out:
            with tarfile.open(mode="w", fileobj=gz_out, format=tarfile.PAX_FORMAT) as tf:
                for arcname, fs_path, is_dir in entries:
                    ti = tarfile.TarInfo(name=arcname)
                    ti.uid = 0
                    ti.gid = 0
                    ti.uname = ""
                    ti.gname = ""
                    ti.mtime = epoch_int
                    ti.pax_headers = {}
                    if is_dir:
                        ti.type = tarfile.DIRTYPE
                        ti.mode = 0o755
                        ti.size = 0
                        tf.addfile(ti)
                    else:
                        data = fs_path.read_bytes()
                        ti.type = tarfile.REGTYPE
                        ti.mode = 0o755 if arcname == exe_arcname else 0o644
                        ti.size = len(data)
                        tf.addfile(ti, io.BytesIO(data))


def create_deterministic_zip(
    stage_stem_dir: Path,
    stem: str,
    out_path: Path,
    source_epoch: int,
    exe_name: str,
) -> None:
    entries = [e for e in collect_sorted_stage_entries(stage_stem_dir, stem) if not e[2]]
    zip_dt = normalize_zip_date_time(source_epoch)
    exe_arcname = f"{stem}/{exe_name}"

    out_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_path, mode="w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for arcname, fs_path, _ in entries:
            data = fs_path.read_bytes()
            zi = zipfile.ZipInfo(filename=arcname, date_time=zip_dt)
            zi.compress_type = zipfile.ZIP_DEFLATED
            zi.create_system = 3  # Unix mode compatibility in external_attr
            zi.create_version = 20
            zi.extract_version = 20
            zi.flag_bits = 0
            zi.volume = 0
            zi.internal_attr = 0
            mode = 0o100755 if arcname == exe_arcname else 0o100644
            zi.external_attr = mode << 16
            zi.extra = b""
            zi.comment = b""
            zf.writestr(zi, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)


def verify_tar_gz_metadata(
    archive_path: Path,
    stem: str,
    source_epoch: int,
    exe_name: str,
) -> None:
    raw_header = archive_path.read_bytes()[:10]
    if len(raw_header) < 10 or raw_header[:3] != b"\x1f\x8b\x08":
        raise AssertionError(f"invalid gzip header in {archive_path}")
    flg = raw_header[3]
    if flg != 0:
        raise AssertionError(f"expected normalized gzip FLG=0 (no filename/extra), got {flg:#x}")
    gz_mtime = struct.unpack("<I", raw_header[4:8])[0]
    if gz_mtime != 0:
        raise AssertionError(f"expected normalized gzip MTIME=0, got {gz_mtime}")

    exe_arcname = f"{stem}/{exe_name}"
    expected_epoch = int(source_epoch)
    with tarfile.open(archive_path, "r:gz") as tf:
        members = tf.getmembers()
        names = [m.name for m in members]
        if names != sorted(names, key=lambda s: s.encode("utf-8")):
            raise AssertionError(f"tar members are not in deterministic UTF-8 order: {names}")
        for m in members:
            if m.uid != 0 or m.gid != 0 or m.uname != "" or m.gname != "":
                raise AssertionError(
                    f"non-normalized tar ownership on {m.name}: uid={m.uid} gid={m.gid} "
                    f"uname={m.uname!r} gname={m.gname!r}"
                )
            if m.mtime != expected_epoch:
                raise AssertionError(
                    f"non-normalized tar mtime on {m.name}: {m.mtime} != {expected_epoch}"
                )
            expected_mode = 0o755 if (m.isdir() or m.name == exe_arcname) else 0o644
            if (m.mode & 0o777) != expected_mode:
                raise AssertionError(
                    f"unexpected tar mode on {m.name}: {oct(m.mode)} != {oct(expected_mode)}"
                )


def verify_zip_metadata(
    archive_path: Path,
    stem: str,
    source_epoch: int,
    exe_name: str,
) -> None:
    expected_dt = normalize_zip_date_time(source_epoch)
    exe_arcname = f"{stem}/{exe_name}"
    with zipfile.ZipFile(archive_path, "r") as zf:
        bad_member = zf.testzip()
        if bad_member is not None:
            raise AssertionError(f"CRC check failed in {archive_path} on member {bad_member}")
        infos = zf.infolist()
        names = [zi.filename for zi in infos]
        if names != sorted(names, key=lambda s: s.encode("utf-8")):
            raise AssertionError(f"zip members are not in deterministic UTF-8 order: {names}")
        for zi in infos:
            if zi.date_time != expected_dt:
                raise AssertionError(
                    f"non-normalized zip date_time on {zi.filename}: {zi.date_time} != {expected_dt}"
                )
            if zi.create_system != 3 or zi.compress_type != zipfile.ZIP_DEFLATED:
                raise AssertionError(
                    f"unexpected zip compression/system metadata on {zi.filename}: "
                    f"sys={zi.create_system} compress={zi.compress_type}"
                )
            if zi.extra != b"" or zi.comment != b"":
                raise AssertionError(f"unexpected zip extra/comment metadata on {zi.filename}")
            expected_mode = 0o100755 if zi.filename == exe_arcname else 0o100644
            actual_mode = zi.external_attr >> 16
            if actual_mode != expected_mode:
                raise AssertionError(
                    f"unexpected zip external_attr mode on {zi.filename}: "
                    f"{oct(actual_mode)} != {oct(expected_mode)}"
                )


def verify_both_formats_twice(
    stage_stem_dir: Path,
    stem: str,
    source_epoch: int,
    exe_name: str,
) -> dict[str, object]:
    """Build both tar.gz and zip twice from identical staged bytes in separate clean dirs."""
    with tempfile.TemporaryDirectory(prefix="egroup_pack_a_") as tmp_a, tempfile.TemporaryDirectory(
        prefix="egroup_pack_b_"
    ) as tmp_b:
        dir_a = Path(tmp_a)
        dir_b = Path(tmp_b)
        stage_a = dir_a / "stage" / stem
        stage_b = dir_b / "stage" / stem
        shutil.copytree(stage_stem_dir, stage_a)
        shutil.copytree(stage_stem_dir, stage_b)

        # Perturb host filesystem mtimes on stage_b so any leak of host stat timestamps is caught.
        perturbed_ts = 1704067200  # 2024-01-01T00:00:00Z
        for root, dirs, files in os.walk(stage_b, topdown=False):
            rp = Path(root)
            for name in files:
                os.utime(rp / name, (perturbed_ts, perturbed_ts))
            for name in dirs:
                os.utime(rp / name, (perturbed_ts, perturbed_ts))
        os.utime(stage_b, (perturbed_ts, perturbed_ts))

        tar_a = dir_a / f"{stem}.tar.gz"
        tar_b = dir_b / f"{stem}.tar.gz"
        create_deterministic_tar_gz(stage_a, stem, tar_a, source_epoch, exe_name)
        create_deterministic_tar_gz(stage_b, stem, tar_b, source_epoch, exe_name)
        verify_tar_gz_metadata(tar_a, stem, source_epoch, exe_name)
        verify_tar_gz_metadata(tar_b, stem, source_epoch, exe_name)
        tar_bytes_a = tar_a.read_bytes()
        tar_bytes_b = tar_b.read_bytes()
        if tar_bytes_a != tar_bytes_b:
            raise AssertionError("deterministic tar.gz check failed: outputs differ across runs")
        tar_sha = sha256_bytes(tar_bytes_a)

        zip_a = dir_a / f"{stem}.zip"
        zip_b = dir_b / f"{stem}.zip"
        create_deterministic_zip(stage_a, stem, zip_a, source_epoch, exe_name)
        create_deterministic_zip(stage_b, stem, zip_b, source_epoch, exe_name)
        verify_zip_metadata(zip_a, stem, source_epoch, exe_name)
        verify_zip_metadata(zip_b, stem, source_epoch, exe_name)
        zip_bytes_a = zip_a.read_bytes()
        zip_bytes_b = zip_b.read_bytes()
        if zip_bytes_a != zip_bytes_b:
            raise AssertionError("deterministic zip check failed: outputs differ across runs")
        zip_sha = sha256_bytes(zip_bytes_a)

        return {
            "tar_gz_bytes": tar_bytes_a,
            "tar_gz_sha256": tar_sha,
            "zip_bytes": zip_bytes_a,
            "zip_sha256": zip_sha,
        }


def extract_archive_to_clean_dir(archive_path: Path, archive_ext: str, dest_dir: Path) -> None:
    dest_resolved = dest_dir.resolve()
    if archive_ext == "tar.gz":
        with tarfile.open(archive_path, "r:gz") as tf:
            for member in tf.getmembers():
                target = (dest_dir / member.name).resolve()
                target.relative_to(dest_resolved)
            tf.extractall(dest_dir, filter="data")
    elif archive_ext == "zip":
        with zipfile.ZipFile(archive_path, "r") as zf:
            for zi in zf.infolist():
                target = (dest_dir / zi.filename).resolve()
                target.relative_to(dest_resolved)
                zf.extract(zi, dest_dir)
                unix_mode = (zi.external_attr >> 16) & 0o777
                if unix_mode and os.name != "nt" and target.is_file():
                    os.chmod(target, unix_mode)
    else:
        raise ValueError(f"unsupported archive_ext: {archive_ext}")


def gfm_heading_slugs(md_text: str) -> set[str]:
    stripped = re.sub(r"^````.*?^````", "", md_text, flags=re.M | re.S)
    stripped = re.sub(r"^```.*?^```", "", stripped, flags=re.M | re.S)
    seen: dict[str, int] = {}
    slugs: set[str] = set()
    for line in stripped.splitlines():
        m = re.match(r"^\s{0,3}#{1,6}\s+(.+?)\s*#*\s*$", line)
        if not m:
            continue
        raw_heading = m.group(1)
        txt = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", raw_heading)
        txt = txt.replace("`", "").strip().lower()
        cleaned = "".join(ch for ch in txt if ch.isalnum() or ch in (" ", "-", "_"))
        base_slug = cleaned.replace(" ", "-")
        if not base_slug:
            continue
        count = seen.get(base_slug, 0)
        seen[base_slug] = count + 1
        slug = base_slug if count == 0 else f"{base_slug}-{count}"
        slugs.add(slug)
    return slugs


def extract_markdown_link_targets(md_text: str) -> list[str]:
    stripped = re.sub(r"^````.*?^````", "", md_text, flags=re.M | re.S)
    stripped = re.sub(r"^```.*?^```", "", stripped, flags=re.M | re.S)
    stripped = re.sub(r"`[^`\n]+`", "", stripped)

    targets: list[str] = []
    for raw in re.findall(r"\[[^\]]*\]\(([^)]+)\)", stripped):
        cleaned = raw.strip()
        if not cleaned:
            continue
        first_token = cleaned.split()[0].strip("<>")
        targets.append(first_token)
    for raw_ref in re.findall(r"^\s*\[[^\]]+\]:\s*(\S+)", stripped, flags=re.M):
        targets.append(raw_ref.strip().strip("<>"))
    return targets


def validate_extracted_links(extracted_stem_dir: Path) -> int:
    stem_resolved = extracted_stem_dir.resolve()
    for required_rel in BUNDLED_REPO_FILES:
        req_path = extracted_stem_dir / Path(required_rel)
        if not req_path.is_file():
            raise AssertionError(f"extracted archive is missing expected file: {required_rel}")

    md_files = sorted(extracted_stem_dir.rglob("*.md"))
    if not md_files:
        raise AssertionError("no Markdown files found in extracted archive")

    slug_cache: dict[Path, set[str]] = {}
    validated_count = 0

    for md_file in md_files:
        content = md_file.read_text(encoding="utf-8")
        for target in extract_markdown_link_targets(content):
            if target.startswith(("https://", "http://", "mailto:")):
                continue
            if target.startswith(("file://", "//")):
                raise AssertionError(
                    f"forbidden non-portable link {target!r} in {md_file.relative_to(extracted_stem_dir)}"
                )

            path_part, sep, fragment = target.partition("#")
            resolved_target = (
                md_file.resolve() if path_part == "" else (md_file.parent / path_part).resolve()
            )
            try:
                resolved_target.relative_to(stem_resolved)
            except ValueError as exc:
                raise AssertionError(
                    f"archive-relative link {target!r} in {md_file.relative_to(extracted_stem_dir)} "
                    f"escapes archive root"
                ) from exc

            if not resolved_target.is_file():
                raise AssertionError(
                    f"broken archive-relative link {target!r} in "
                    f"{md_file.relative_to(extracted_stem_dir)} -> missing {resolved_target}"
                )

            if sep and fragment and resolved_target.suffix.lower() == ".md":
                if resolved_target not in slug_cache:
                    slug_cache[resolved_target] = gfm_heading_slugs(
                        resolved_target.read_text(encoding="utf-8")
                    )
                if fragment.lower() not in slug_cache[resolved_target]:
                    raise AssertionError(
                        f"broken heading anchor #{fragment} in link {target!r} from "
                        f"{md_file.relative_to(extracted_stem_dir)}"
                    )

            validated_count += 1

    return validated_count


def verify_extracted_executable(
    extracted_stem_dir: Path,
    exe_name: str,
    pkg_version: str,
) -> dict[str, object]:
    exe_path = extracted_stem_dir / exe_name
    if not exe_path.is_file():
        raise AssertionError(f"missing extracted executable: {exe_path}")

    if os.name != "nt":
        mode = exe_path.stat().st_mode & 0o777
        if mode != 0o755:
            raise AssertionError(f"expected extracted executable mode 0o755, got {oct(mode)}")
        if not os.access(exe_path, os.X_OK):
            raise AssertionError(f"extracted executable is not marked executable: {exe_path}")

    env = os.environ.copy()
    for var in CLEARED_SECRET_ENV_VARS:
        env.pop(var, None)

    ver_proc = subprocess.run(
        [str(exe_path.resolve()), "--version"],
        cwd=extracted_stem_dir,
        env=env,
        capture_output=True,
        check=True,
    )
    if ver_proc.stdout.startswith(b"\xef\xbb\xbf"):
        raise AssertionError("--version output must not start with UTF-8 BOM")
    ver_text = ver_proc.stdout.decode("utf-8").strip()
    expected_ver = f"korea-egroup-mcp {pkg_version}"
    if expected_ver not in ver_text:
        raise AssertionError(f"unexpected --version output: {ver_text!r} (expected {expected_ver!r})")

    ops_proc = subprocess.run(
        [str(exe_path.resolve()), "operations", "--format", "json"],
        cwd=extracted_stem_dir,
        env=env,
        capture_output=True,
        check=True,
    )
    if ops_proc.stdout.startswith(b"\xef\xbb\xbf"):
        raise AssertionError("operations JSON output must not start with UTF-8 BOM")
    ops_json = json.loads(ops_proc.stdout.decode("utf-8"))
    ops_count = ops_json.get("count")
    if ops_count != 16 or len(ops_json.get("operations", [])) != 16:
        raise AssertionError(f"expected 16 operations from extracted binary, got count={ops_count}")

    return {
        "executed": True,
        "version_output": ver_text,
        "operations_count": ops_count,
    }


def inspect_linux_elf(bin_path: Path) -> dict[str, object] | None:
    data = bin_path.read_bytes()
    if len(data) < 64 or data[:4] != b"\x7fELF" or data[4] != 2 or data[5] != 1:
        return None

    e_phoff = struct.unpack_from("<Q", data, 32)[0]
    e_shoff = struct.unpack_from("<Q", data, 40)[0]
    e_phentsize, e_phnum, e_shentsize, e_shnum, _ = struct.unpack_from("<HHHHH", data, 54)

    interp: str | None = None
    for i in range(e_phnum):
        off = e_phoff + i * e_phentsize
        p_type = struct.unpack_from("<I", data, off)[0]
        if p_type == 3:  # PT_INTERP
            p_offset, _, _, p_filesz = struct.unpack_from("<QQQQ", data, off + 8)
            interp = data[p_offset : p_offset + p_filesz].rstrip(b"\x00").decode("utf-8", "replace")
            break

    sections = []
    for i in range(e_shnum):
        off = e_shoff + i * e_shentsize
        sh_type = struct.unpack_from("<I", data, off + 4)[0]
        sh_offset, sh_size = struct.unpack_from("<QQ", data, off + 24)
        sh_link = struct.unpack_from("<I", data, off + 40)[0]
        sh_entsize = struct.unpack_from("<Q", data, off + 56)[0]
        sections.append((sh_type, sh_offset, sh_size, sh_link, sh_entsize))

    def read_cstr(strtab: bytes, idx: int) -> str:
        end = strtab.find(b"\x00", idx)
        raw = strtab[idx:] if end == -1 else strtab[idx:end]
        return raw.decode("utf-8", "replace")

    needed_libs: list[str] = []
    verneed_map: dict[str, list[str]] = {}

    for sh_type, sh_offset, sh_size, sh_link, sh_entsize in sections:
        if sh_link >= len(sections):
            continue
        str_off, str_sz = sections[sh_link][1], sections[sh_link][2]
        strtab = data[str_off : str_off + str_sz]

        if sh_type == 6 and sh_entsize >= 16:  # SHT_DYNAMIC
            for pos in range(sh_offset, sh_offset + sh_size, sh_entsize):
                d_tag, d_val = struct.unpack_from("<qQ", data, pos)
                if d_tag == 0:
                    break
                if d_tag == 1:  # DT_NEEDED
                    needed_libs.append(read_cstr(strtab, d_val))
        elif sh_type == 0x6FFFFFFE:  # SHT_GNU_verneed
            pos = sh_offset
            while pos + 16 <= sh_offset + sh_size:
                _, vn_cnt, vn_file, vn_aux, vn_next = struct.unpack_from("<HHIII", data, pos)
                file_name = read_cstr(strtab, vn_file)
                vers: list[str] = []
                aux_pos = pos + vn_aux
                for _ in range(vn_cnt):
                    if aux_pos + 16 > sh_offset + sh_size:
                        break
                    _, _, _, vna_name, vna_next = struct.unpack_from("<IHHII", data, aux_pos)
                    vers.append(read_cstr(strtab, vna_name))
                    if vna_next == 0:
                        break
                    aux_pos += vna_next
                verneed_map[file_name] = sorted(set(vers))
                if vn_next == 0:
                    break
                pos += vn_next

    glibc_versions = sorted(
        {
            v
            for vers in verneed_map.values()
            for v in vers
            if v.startswith("GLIBC_")
        },
        key=lambda s: [int(p) for p in s.removeprefix("GLIBC_").split(".")],
    )
    openssl_versions = sorted(
        {
            v
            for vers in verneed_map.values()
            for v in vers
            if v.startswith("OPENSSL_")
        }
    )

    return {
        "pt_interp": interp,
        "dt_needed": needed_libs,
        "verneed": verneed_map,
        "glibc_versions": glibc_versions,
        "max_glibc_version": glibc_versions[-1] if glibc_versions else None,
        "openssl_versions": openssl_versions,
    }


def run_probe_cmd(args: list[str]) -> str | None:
    try:
        proc = subprocess.run(args, capture_output=True, text=True, timeout=15, check=False)
        if proc.returncode != 0:
            return None
        out = (proc.stdout or proc.stderr).strip()
        return out if out else None
    except OSError:
        return None


def first_line(text: str | None) -> str | None:
    return text.splitlines()[0].strip() if text else None


def collect_sdk_and_runtime_inputs(bin_path: Path) -> dict[str, object]:
    info: dict[str, object] = {}
    if sys.platform.startswith("linux"):
        info["uname"] = run_probe_cmd(["uname", "-srvmo"])
        info["cc_version"] = first_line(run_probe_cmd(["cc", "--version"]))
        info["ld_version"] = first_line(run_probe_cmd(["ld", "--version"]))
        info["glibc_ldd"] = first_line(run_probe_cmd(["ldd", "--version"]))
        info["openssl_pkg_config"] = run_probe_cmd(["pkg-config", "--modversion", "openssl"])
        info["openssl_cli"] = first_line(run_probe_cmd(["openssl", "version"]))
        os_rel = Path("/etc/os-release")
        if os_rel.is_file():
            kv = {}
            for line in os_rel.read_text(encoding="utf-8", errors="replace").splitlines():
                if "=" in line:
                    k, v = line.split("=", 1)
                    if k in ("NAME", "VERSION_ID", "PRETTY_NAME"):
                        kv[k] = v.strip().strip('"')
            info["os_release"] = kv
    elif sys.platform == "darwin":
        info["sw_vers"] = run_probe_cmd(["sw_vers"])
        info["macos_sdk_version"] = run_probe_cmd(["xcrun", "--sdk", "macosx", "--show-sdk-version"])
        info["macos_sdk_build_version"] = run_probe_cmd(
            ["xcrun", "--sdk", "macosx", "--show-sdk-build-version"]
        )
        info["xcodebuild_version"] = run_probe_cmd(["xcodebuild", "-version"])
        info["clang_version"] = first_line(run_probe_cmd(["clang", "--version"]))
    elif sys.platform == "win32":
        info["vc_tools_version_env"] = os.environ.get("VCToolsVersion")
        info["windows_sdk_version_env"] = os.environ.get("WindowsSDKVersion")
        vswhere = Path(
            os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")
        ) / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
        if vswhere.is_file():
            raw_vs = run_probe_cmd([str(vswhere), "-latest", "-products", "*", "-format", "json"])
            if raw_vs:
                try:
                    parsed_vs = json.loads(raw_vs)
                    if parsed_vs:
                        top = parsed_vs[0]
                        info["vs_installation_version"] = top.get("installationVersion")
                        info["vs_display_name"] = top.get("displayName")
                        inst_path = top.get("installationPath")
                        if inst_path:
                            vc_ver_file = (
                                Path(inst_path)
                                / "VC"
                                / "Auxiliary"
                                / "Build"
                                / "Microsoft.VCToolsVersion.default.txt"
                            )
                            if vc_ver_file.is_file():
                                info["vc_tools_default_version"] = vc_ver_file.read_text(
                                    encoding="utf-8"
                                ).strip()
                except json.JSONDecodeError:
                    pass
        kits_dir = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")) / "Windows Kits" / "10" / "Include"
        if kits_dir.is_dir():
            sdk_versions = sorted(p.name for p in kits_dir.iterdir() if p.is_dir())
            info["installed_windows_10_sdks"] = sdk_versions

    elf_info = inspect_linux_elf(bin_path)
    if elf_info is not None:
        info["elf_binary_requirements"] = elf_info

    return info


def git_head_metadata(repo_root: Path) -> tuple[str, int]:
    commit = subprocess.run(
        ["git", "rev-parse", "HEAD"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    epoch_str = subprocess.run(
        ["git", "show", "-s", "--format=%ct", "HEAD"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    return commit, int(epoch_str)


def append_step_summary(markdown: str) -> None:
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with Path(summary_path).open("a", encoding="utf-8", newline="\n") as sf:
            sf.write(markdown)
            if not markdown.endswith("\n"):
                sf.write("\n")


def cmd_package(args: argparse.Namespace) -> int:
    repo_root = Path(args.repo_root).resolve()
    cargo_toml = repo_root / "Cargo.toml"
    with cargo_toml.open("rb") as f:
        cargo_meta = tomllib.load(f)

    pkg_name = cargo_meta["package"]["name"]
    pkg_version = cargo_meta["package"]["version"]
    if pkg_name != "korea-egroup-mcp":
        raise AssertionError(f"unexpected Cargo package name: {pkg_name}")

    if args.ref_type == "tag":
        expected_tag = f"v{pkg_version}"
        if args.ref_name != expected_tag:
            raise AssertionError(
                f"Git tag {args.ref_name!r} does not match Cargo.toml version {expected_tag!r}"
            )
        version_label = args.ref_name
    else:
        version_label = f"v{pkg_version}"

    target = args.target
    archive_ext = args.archive_ext
    if archive_ext not in ("tar.gz", "zip"):
        raise ValueError(f"unsupported --archive-ext: {archive_ext}")

    exe_name = executable_name_for_target(target)
    bin_path = (
        Path(args.bin_path).resolve()
        if args.bin_path
        else (repo_root / "target" / target / "release" / exe_name).resolve()
    )
    if not bin_path.is_file():
        raise FileNotFoundError(f"missing compiled release binary: {bin_path}")

    if args.source_commit and args.source_date_epoch is not None:
        source_commit = args.source_commit
        source_epoch = int(args.source_date_epoch)
    else:
        source_commit, source_epoch = git_head_metadata(repo_root)

    stem = f"{pkg_name}-{version_label}-{target}"
    dist_dir = Path(args.dist_dir).resolve()
    dist_dir.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="egroup_stage_") as tmp_stage_root:
        stage_stem_dir = Path(tmp_stage_root) / stem
        staged_files = stage_release_tree(repo_root, bin_path, exe_name, stage_stem_dir)
        double_pack = verify_both_formats_twice(stage_stem_dir, stem, source_epoch, exe_name)

    archive_name = f"{stem}.{archive_ext}"
    archive_path = dist_dir / archive_name
    if archive_ext == "tar.gz":
        archive_bytes = double_pack["tar_gz_bytes"]
        archive_sha256 = str(double_pack["tar_gz_sha256"])
    else:
        archive_bytes = double_pack["zip_bytes"]
        archive_sha256 = str(double_pack["zip_sha256"])
    assert isinstance(archive_bytes, bytes)
    archive_path.write_bytes(archive_bytes)

    sha_file = dist_dir / f"{archive_name}.sha256"
    sha_file.write_text(f"{archive_sha256}  {archive_name}\n", encoding="utf-8", newline="\n")

    # Extract the produced release archive into a clean directory outside the repo and verify it.
    with tempfile.TemporaryDirectory(prefix="egroup_extract_verify_") as tmp_extract:
        extract_root = Path(tmp_extract)
        extract_archive_to_clean_dir(archive_path, archive_ext, extract_root)
        extracted_stem_dir = extract_root / stem
        if not extracted_stem_dir.is_dir():
            raise AssertionError(f"missing extracted root directory: {extracted_stem_dir}")
        validated_links = validate_extracted_links(extracted_stem_dir)
        if args.skip_exec:
            exec_result: dict[str, object] = {
                "executed": False,
                "reason": "skipped via --skip-exec",
            }
        else:
            exec_result = verify_extracted_executable(extracted_stem_dir, exe_name, pkg_version)

    exe_sha256 = sha256_file(bin_path)
    cargo_lock_path = repo_root / "Cargo.lock"
    cargo_lock_sha256 = sha256_file(cargo_lock_path) if cargo_lock_path.is_file() else None
    rustc_vv = run_probe_cmd(["rustc", "-vV"])
    cargo_v = first_line(run_probe_cmd(["cargo", "-V"]))

    build_inputs = {
        "schema_version": 1,
        "package_name": pkg_name,
        "package_version": pkg_version,
        "version_label": version_label,
        "target": target,
        "archive_name": archive_name,
        "archive_ext": archive_ext,
        "source_commit": source_commit,
        "source_date_epoch": source_epoch,
        "cargo_lock_sha256": cargo_lock_sha256,
        "executable_name": exe_name,
        "executable_size_bytes": bin_path.stat().st_size,
        "executable_sha256": exe_sha256,
        "archive_size_bytes": archive_path.stat().st_size,
        "archive_sha256": archive_sha256,
        "bundled_files": staged_files,
        "determinism_verification": {
            "tar_gz_twice_identical": True,
            "tar_gz_sha256": double_pack["tar_gz_sha256"],
            "zip_twice_identical": True,
            "zip_sha256": double_pack["zip_sha256"],
            "validated_archive_relative_links": validated_links,
        },
        "extracted_binary_verification": exec_result,
        "runner": {
            "runner_os": os.environ.get("RUNNER_OS", platform.system()),
            "runner_arch": os.environ.get("RUNNER_ARCH", platform.machine()),
            "image_os": os.environ.get("ImageOS"),
            "image_version": os.environ.get("ImageVersion"),
            "platform": platform.platform(),
        },
        "toolchain": {
            "rustc_verbose": rustc_vv,
            "cargo_version": cargo_v,
            "python_version": sys.version.split()[0],
            "zlib_version": zlib.ZLIB_VERSION,
            "zlib_runtime_version": getattr(zlib, "ZLIB_RUNTIME_VERSION", zlib.ZLIB_VERSION),
        },
        "sdk_and_runtime_inputs": collect_sdk_and_runtime_inputs(bin_path),
        "reproducibility_note": (
            "Archive packaging (tar.gz and zip) is deterministic for identical staged bytes. "
            "Independent cross-run binary reproducibility requires comparing executable_sha256 "
            "and archive_sha256 across at least two nonpublishing runs per target."
        ),
    }

    inputs_file = dist_dir / f"build-inputs-{target}.json"
    inputs_file.write_text(
        json.dumps(build_inputs, indent=2, sort_keys=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )

    summary_md = (
        f"### Release Packaging (`{target}`)\n\n"
        f"- **Source commit**: `{source_commit}` (`SOURCE_DATE_EPOCH={source_epoch}`)\n"
        f"- **Executable (`{exe_name}`) SHA-256**: `{exe_sha256}`\n"
        f"- **Archive (`{archive_name}`) SHA-256**: `{archive_sha256}`\n"
        f"- **Deterministic double-pack (`tar.gz` & `zip`)**: verified twice in clean directories\n"
        f"- **Validated archive-relative Markdown links**: `{validated_links}`\n"
        f"- **Extracted binary check**: `{json.dumps(exec_result)}`\n"
    )
    append_step_summary(summary_md)
    print(summary_md)
    return 0


def cmd_consolidate(args: argparse.Namespace) -> int:
    artifacts_dir = Path(args.artifacts_dir).resolve()
    sha_files = sorted(artifacts_dir.glob("*.sha256"), key=lambda p: p.name.encode("utf-8"))
    if args.expect_count is not None and len(sha_files) != args.expect_count:
        raise AssertionError(
            f"expected {args.expect_count} .sha256 files in {artifacts_dir}, found {len(sha_files)}"
        )
    if not sha_files:
        raise AssertionError(f"no .sha256 files found in {artifacts_dir}")

    entries: list[tuple[str, str]] = []
    for sf in sha_files:
        line = sf.read_text(encoding="utf-8").strip()
        parts = line.split()
        if len(parts) != 2:
            raise AssertionError(f"malformed checksum line in {sf}: {line!r}")
        digest, fname = parts
        archive_path = artifacts_dir / fname
        if not archive_path.is_file():
            raise AssertionError(f"missing archive referenced by {sf.name}: {fname}")
        actual = sha256_file(archive_path)
        if actual != digest.lower():
            raise AssertionError(
                f"SHA-256 mismatch for {fname}: expected {digest}, computed {actual}"
            )
        entries.append((actual, fname))

    entries.sort(key=lambda item: item[1].encode("utf-8"))
    sums_text = "".join(f"{digest}  {fname}\n" for digest, fname in entries)
    sums_path = artifacts_dir / "SHA256SUMS.txt"
    sums_path.write_text(sums_text, encoding="utf-8", newline="\n")

    input_files = sorted(
        artifacts_dir.glob("build-inputs-*.json"), key=lambda p: p.name.encode("utf-8")
    )
    if args.expect_count is not None and len(input_files) != args.expect_count:
        raise AssertionError(
            f"expected {args.expect_count} build-inputs-*.json files, found {len(input_files)}"
        )

    targets_data = [json.loads(p.read_text(encoding="utf-8")) for p in input_files]
    targets_data.sort(key=lambda d: str(d["target"]).encode("utf-8"))

    expected_map = {fname: digest for digest, fname in entries}
    for td in targets_data:
        aname = td["archive_name"]
        if expected_map.get(aname) != td["archive_sha256"]:
            raise AssertionError(
                f"build-inputs archive_sha256 mismatch for {aname}: "
                f"{td['archive_sha256']} != {expected_map.get(aname)}"
            )
        det = td["determinism_verification"]
        if not (det["tar_gz_twice_identical"] and det["zip_twice_identical"]):
            raise AssertionError(f"determinism verification incomplete for {td['target']}")

    consolidated = {
        "schema_version": 1,
        "reproducibility_status": (
            "Archive generation is deterministic for identical staged bytes; "
            "compare executable_sha256 and archive_sha256 across two independent "
            "nonpublishing workflow runs per target before claiming cross-run binary reproducibility."
        ),
        "targets": targets_data,
    }
    consolidated_path = artifacts_dir / "BUILD_INPUTS.json"
    consolidated_path.write_text(
        json.dumps(consolidated, indent=2, sort_keys=False) + "\n",
        encoding="utf-8",
        newline="\n",
    )

    rows = [
        "### Consolidated Release Hashes & Build Inputs\n",
        "| Target | Runner Image | Toolchain | Executable SHA-256 | Archive SHA-256 |",
        "| --- | --- | --- | --- | --- |",
    ]
    for td in targets_data:
        runner = td.get("runner", {})
        img = (
            f"{runner.get('image_os')}/{runner.get('image_version')}"
            if runner.get("image_os")
            else str(runner.get("platform", ""))
        )
        rustc_first = first_line(td.get("toolchain", {}).get("rustc_verbose")) or "unknown"
        rows.append(
            f"| `{td['target']}` | `{img}` | `{rustc_first}` | "
            f"`{td['executable_sha256']}` | `{td['archive_sha256']}` |"
        )
    rows.append(
        "\n> Note: Archive outputs are verified deterministic for identical staged bytes. "
        "Compare `Executable SHA-256` and `Archive SHA-256` across two independent nonpublishing "
        "runs before claiming cross-run binary reproducibility.\n"
    )
    table_md = "\n".join(rows)
    append_step_summary(table_md)
    print(sums_text)
    print(table_md)
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)

    p_pkg = sub.add_parser("package", help="Stage, deterministically archive, extract, and verify")
    p_pkg.add_argument("--repo-root", default=".")
    p_pkg.add_argument("--target", required=True)
    p_pkg.add_argument("--archive-ext", required=True, choices=("tar.gz", "zip"))
    p_pkg.add_argument("--ref-name", default=os.environ.get("REF_NAME", ""))
    p_pkg.add_argument("--ref-type", default=os.environ.get("REF_TYPE", "branch"))
    p_pkg.add_argument("--bin-path", default=None)
    p_pkg.add_argument("--dist-dir", default="dist")
    p_pkg.add_argument("--source-commit", default=None)
    p_pkg.add_argument("--source-date-epoch", type=int, default=None)
    p_pkg.add_argument("--skip-exec", action="store_true")
    p_pkg.set_defaults(func=cmd_package)

    p_con = sub.add_parser("consolidate", help="Assemble SHA256SUMS.txt and BUILD_INPUTS.json")
    p_con.add_argument("--artifacts-dir", required=True)
    p_con.add_argument("--expect-count", type=int, default=None)
    p_con.set_defaults(func=cmd_consolidate)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    return int(args.func(args))


if __name__ == "__main__":
    raise SystemExit(main())
