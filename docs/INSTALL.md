# 설치와 MCP 연결

[저장소 소개](../README.md) · [English](INSTALL.en.md)

컴파일러 없이 실행하려면 [GitHub 배포 파일](#github-배포-파일)을 받으세요. Rust 도구 모음이 있다면 [Cargo 설치](#cargo-설치)를 사용하세요.

## GitHub 배포 파일

[v0.1.0 릴리스](https://github.com/kyu7002/korea-egroup-mcp/releases/tag/v0.1.0)에서 운영체제와 CPU 아키텍처에 맞는 압축 파일 하나와 [`SHA256SUMS.txt`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/SHA256SUMS.txt)를 같은 폴더에 받으세요.

| 운영체제 | 아키텍처 | 직접 다운로드 |
| --- | --- | --- |
| Windows | x64 | [`x86_64-pc-windows-msvc.zip`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | ARM64 | [`aarch64-pc-windows-msvc.zip`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-aarch64-pc-windows-msvc.zip) |
| macOS | Apple Silicon | [`aarch64-apple-darwin.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel | [`x86_64-apple-darwin.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux (GNU) | x64 | [`x86_64-unknown-linux-gnu.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux (GNU) | ARM64 | [`aarch64-unknown-linux-gnu.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-aarch64-unknown-linux-gnu.tar.gz) |

Linux 파일은 GNU/glibc 환경용입니다. 공개된 `v0.1.0` Linux(x64·ARM64) 바이너리는 `GLIBC_2.34`와 `OPENSSL_3.0.0`(`libssl.so.3`·`libcrypto.so.3`) 심볼을 참조하며, 실시간 HTTPS 조회에는 시스템 CA 인증서(`ca-certificates`)가 필요합니다. x64 배포 바이너리는 격리된 최소 환경에서 AlmaLinux 9(`glibc 2.34`), Ubuntu 22.04+(`glibc 2.35+`), `libssl3`를 설치한 Debian 12+(`glibc 2.36+`) 실행을 확인했고 Ubuntu 20.04(`glibc 2.31`)에서는 동작하지 않습니다([호환성 문서](COMPATIBILITY.md)). `libssl.so.3` 또는 `GLIBC_*` 오류가 나면 시스템 라이브러리 버전을 확인하거나 [소스 빌드](#소스-빌드) 요구 사항을 확인하세요.

파일을 내려받은 폴더에서 아래 명령을 실행하세요. 체크섬이 맞으면 압축을 풉니다. 다른 아키텍처라면 표의 실제 파일명으로 바꾸세요. Windows 예시는 마지막 줄의 폴더명도 바꿉니다.

### Windows PowerShell

```powershell
$archive = 'korea-egroup-mcp-v0.1.0-x86_64-pc-windows-msvc.zip'
$entries = @(Get-Content -LiteralPath SHA256SUMS.txt | Where-Object { ($_ -split '\s+', 2)[1] -ceq $archive })
if ($entries.Count -ne 1) { throw 'Missing or duplicate checksum entry' }
$expected = ($entries[0] -split '\s+', 2)[0]
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ine $expected) { throw 'SHA-256 mismatch' }
Expand-Archive -LiteralPath $archive -DestinationPath .
& '.\korea-egroup-mcp-v0.1.0-x86_64-pc-windows-msvc\korea-egroup-mcp.exe' --version
```

### macOS

```bash
archive=korea-egroup-mcp-v0.1.0-aarch64-apple-darwin.tar.gz
awk -v name="$archive" '$2 == name { print; n++ } END { if (n != 1) exit 1 }' SHA256SUMS.txt > "$archive.check" &&
  shasum -a 256 -c "$archive.check" &&
  tar -xzf "$archive" &&
  "./${archive%.tar.gz}/korea-egroup-mcp" --version
```

### Linux

```bash
archive=korea-egroup-mcp-v0.1.0-x86_64-unknown-linux-gnu.tar.gz
awk -v name="$archive" '$2 == name { print; n++ } END { if (n != 1) exit 1 }' SHA256SUMS.txt > "$archive.check" &&
  sha256sum -c "$archive.check" &&
  tar -xzf "$archive" &&
  "./${archive%.tar.gz}/korea-egroup-mcp" --version
```

압축에서 꺼낸 실행 파일을 PATH에 있는 디렉터리에 두거나 절대 경로로 실행하세요. MCP 클라이언트에서도 절대 경로를 지정할 수 있습니다.

## Cargo 설치

crates.io의 0.1.0을 빌드하여 설치합니다. [버전 메타데이터](https://crates.io/api/v1/crates/korea-egroup-mcp/0.1.0)에서 패키지 정보를 확인할 수 있습니다. Rust 1.88 이상(에디션 2024)과 플랫폼의 기본 링커 및 빌드 도구가 필요합니다. Windows는 MSVC 도구 모음, macOS는 Xcode Command Line Tools를 준비하세요. Linux는 C 도구 모음, OpenSSL 개발 헤더와 `pkg-config`가 필요합니다.

```bash
# Debian / Ubuntu
sudo apt-get install pkg-config libssl-dev ca-certificates

# Fedora
sudo dnf install pkgconf-pkg-config openssl-devel ca-certificates
```

```bash
cargo install korea-egroup-mcp --version 0.1.0 --locked
```

Cargo 설치 디렉터리의 `bin`(기본값 `~/.cargo/bin`)이 PATH에 있는지 확인하세요.

## 소스 빌드

공개 저장소의 `v0.1.0` 소스 디렉터리에서 실행하세요. 첫 줄은 `target/release/`에 실행 파일을 만들고, 둘째 줄은 실행 파일을 Cargo의 `bin`에 설치합니다. 빌드 도구와 라이브러리는 Cargo 설치와 같습니다.

```bash
cargo build --release --locked
cargo install --path . --locked
```

## 오프라인 확인

설치한 실행 파일을 PATH에서 찾을 수 있다면 다음 두 줄을 실행하세요. 절대 경로로 실행하는 경우 각 줄의 명령 이름을 해당 경로로 바꾸세요. 두 명령에는 API 키가 필요 없습니다. 목록의 `count`는 `16`입니다.

```bash
korea-egroup-mcp --version
korea-egroup-mcp operations --format json
```

## 실시간 조회용 API 키

| 환경변수 | 용도 |
| --- | --- |
| `EGROUP_API_KEY` | 공공데이터포털 공정위 키. `DATA_GO_KR_API_KEY`는 기본 변수가 없을 때 사용합니다. |
| `DART_API_KEY` | OpenDART 실시간 조회용 키. `OPENDART_API_KEY`는 기본 변수가 없을 때 사용합니다. |
| `EGROUP_CACHE_DIR` | 선택적 디스크 캐시 경로. 작업 디렉터리 안의 상대 경로를 지정합니다. 기본값은 디스크에 저장하지 않습니다. |

공정위 API는 [공공데이터포털](https://www.data.go.kr/)에서 데이터셋별 활용 승인을 받아야 합니다. 발급받은 Decoding 키나 Encoding 키를 쓸 수 있습니다. OpenDART는 [OpenDART](https://opendart.fss.or.kr/)에서 키를 발급받으세요. 설치, 오퍼레이션 목록, 오프라인 조인에는 키가 필요 없습니다.

프로그램은 실행 프로세스의 환경변수에서 키를 읽습니다. `.env` 자동 로딩과 CLI·MCP 도구의 키 인자는 제공하지 않습니다. 아래 예제는 변수 이름과 셸 문법을 보여 줍니다. 실제 값은 셸 기록이나 공유 문서에 남기지 말고 사용하는 비밀 관리 도구에서 주입하세요.

```powershell
$env:EGROUP_API_KEY = '<KFTC_API_KEY>'
# $env:DART_API_KEY = '<OPENDART_API_KEY>'
```

```bash
export EGROUP_API_KEY='<KFTC_API_KEY>'
# export DART_API_KEY='<OPENDART_API_KEY>'
```

## MCP 클라이언트에 연결

이 서버의 실행 명령은 `korea-egroup-mcp mcp`입니다. 서버는 로컬 stdio로 연결합니다. 아래 설정은 클라이언트 공식 문서를 기준으로 작성했습니다. [호환성 문서](COMPATIBILITY.md)에서 배포 바이너리 검사와 클라이언트 검증 범위를 확인할 수 있습니다.

파일 조인 또는 디스크 캐시를 쓰려면 서버가 시작되는 작업 디렉터리를 확인하세요. 아래 예제의 경로는 자신의 경로로 바꾸고, 클라이언트가 PATH에서 서버를 찾지 못하면 `command`에 실행 파일의 절대 경로를 적으세요. Windows JSON에서는 `"C:/tools/korea-egroup-mcp.exe"`와 같이 쓸 수 있습니다.

### Google Antigravity CLI

프로젝트의 `.agents/mcp_config.json`에서 기존 `mcpServers`에 항목을 추가한 뒤 `agy`의 `/mcp`에서 상태를 확인하세요. 실시간 조회용 변수가 서버에 전달되도록 설정하세요. `env`에 실제 값이 필요한 경우 공유하는 프로젝트 파일에 넣지 마세요. [Google Antigravity CLI MCP 문서](https://antigravity.google/docs/cli/mcp/)

```json
{
  "mcpServers": {
    "korea-egroup-mcp": {
      "command": "korea-egroup-mcp",
      "args": ["mcp"],
      "cwd": "/absolute/path/to/workspace"
    }
  }
}
```

### OpenAI Codex CLI

신뢰하는 프로젝트의 `.codex/config.toml`에 추가합니다. `env_vars`는 클라이언트를 실행한 환경의 변수를 서버에 전달합니다. `codex mcp list`로 등록 여부를 확인하세요. [Codex MCP 문서](https://developers.openai.com/codex/mcp)

```toml
[mcp_servers.korea_egroup_mcp]
command = "korea-egroup-mcp"
args = ["mcp"]
cwd = "/absolute/path/to/workspace"
env_vars = ["EGROUP_API_KEY", "DATA_GO_KR_API_KEY", "DART_API_KEY", "OPENDART_API_KEY"]
```

### Anthropic Claude Code

연결할 프로젝트의 터미널에서 다음 명령을 실행하세요. 기본 등록 범위는 현재 프로젝트의 로컬 설정입니다. 세션의 `/mcp`에서도 상태를 확인할 수 있습니다. [Claude Code MCP 문서](https://code.claude.com/docs/en/mcp)

```bash
claude mcp add --transport stdio korea-egroup-mcp -- korea-egroup-mcp mcp
claude mcp list
```

프로젝트의 `.mcp.json`에서 관리하려면 아래처럼 프로세스 환경의 변수를 참조할 수 있습니다. 오프라인에서만 쓸 경우 `env` 항목을 빼세요.

```json
{
  "mcpServers": {
    "korea-egroup-mcp": {
      "type": "stdio",
      "command": "korea-egroup-mcp",
      "args": ["mcp"],
      "env": {
        "EGROUP_API_KEY": "${EGROUP_API_KEY}"
      }
    }
  }
}
```

## 공식 MCP Registry

[`io.github.kyu7002/korea-egroup-mcp` 버전 `0.1.0` 등록 정보](https://registry.modelcontextprotocol.io/v0.1/servers/io.github.kyu7002%2Fkorea-egroup-mcp/versions/0.1.0)에는 Cargo 패키지 이름과 stdio 실행 인자 `mcp`가 들어 있습니다. 이 항목은 서버를 찾기 위한 메타데이터입니다. 사용하는 클라이언트의 설치 기능에 따라 위의 직접 설치와 설정이 필요할 수 있습니다. 현재 공개된 `0.1.0` 등록 정보는 `EGROUP_API_KEY`를 필수로 표시하지만, 서버 실행과 오프라인 기능에는 키가 필요하지 않습니다. 저장소의 후보 매니페스트(`server.json`)는 다음 Registry 게시를 대비해 시작 시 `EGROUP_API_KEY`와 `DART_API_KEY`를 모두 비밀 선택 항목으로 두고, 실시간 `egroup_get_public_ym`·`egroup_query` 호출에 `EGROUP_API_KEY`가 필요하다고 기록합니다.
