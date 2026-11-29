# Third-Party Software & Data Notices

`korea-egroup-mcp` source code is licensed under the [MIT License](LICENSE).

When `korea-egroup-mcp` is compiled or distributed in binary form, it links open-source Rust crates locked in `Cargo.lock` and uses platform TLS libraries for outbound HTTPS verification. All direct and transitive Rust dependencies in `Cargo.lock` use permissive open-source licenses (`MIT`, `MIT-0`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-3-Clause`, `ISC`, `Unicode-3.0`, `Zlib`, `Unlicense`, `CC0-1.0`, `BSL-1.0`, `CDLA-Permissive-2.0`), enforced via [`deny.toml`](deny.toml).

Where a dependency offers disjunctive (`OR`) multi-licensing (for example `MIT OR Apache-2.0`, `Apache-2.0 OR ISC OR MIT`, `Apache-2.0 OR BSL-1.0`, or `r-efi`'s `MIT OR Apache-2.0 OR LGPL-2.1-or-later`), `korea-egroup-mcp` elects the permissive **`MIT`** or **`Apache-2.0`** option (never `LGPL` or copyleft).

---

## 1. Direct Rust Dependencies (`Cargo.toml` / `Cargo.lock`)

| Crate | Locked Version | Declared SPDX Expression |
|---|---|---|
| `chrono` | `0.4.45` | `MIT OR Apache-2.0` |
| `clap` | `4.6.10` | `MIT OR Apache-2.0` |
| `csv` | `1.4.0` | `Unlicense OR MIT` |
| `encoding_rs` | `0.8.44` | `(Apache-2.0 OR MIT) AND BSD-3-Clause` |
| `moka` | `0.12.16` | `(MIT OR Apache-2.0) AND Apache-2.0` |
| `percent-encoding` | `2.3.2` | `MIT OR Apache-2.0` |
| `quick-xml` | `0.42.0` | `MIT` |
| `reqwest` | `0.13.5` | `MIT OR Apache-2.0` |
| `rmcp` | `3.12.0` | `MIT OR Apache-2.0` |
| `rust_decimal` | `1.43.0` | `MIT` |
| `rustls` | `0.23.46` | `Apache-2.0 OR ISC OR MIT` |
| `schemars` | `1.2.3` | `MIT` |
| `serde` | `1.0.229` | `MIT OR Apache-2.0` |
| `serde_json` | `1.0.154` | `MIT OR Apache-2.0` |
| `sha2` | `0.11.2` | `MIT OR Apache-2.0` |
| `thiserror` | `2.0.21` | `MIT OR Apache-2.0` |
| `tokio` | `1.54.1` | `MIT` |
| `tracing` | `0.1.44` | `MIT` |
| `tracing-subscriber` | `0.3.23` | `MIT` |
| `url` | `2.5.9` | `MIT OR Apache-2.0` |
| `zeroize` | `1.9.2` | `Apache-2.0 OR MIT` |
| `zip` | `9.7.3` | `MIT` |
| `tempfile` *(dev-only)* | `3.27.0` | `MIT OR Apache-2.0` |

### Scoped Platform TLS & OpenSSL Transitive Crates (`reqwest/native-tls`)

To interoperate safely with `opendart.fss.or.kr` (which negotiates TLS 1.2 non-ECDHE cipher suites) while preserving `rustls` (`ring` + `rustls-platform-verifier`) for KFTC (`apis.data.go.kr`), `reqwest` pulls in the following platform-scoped TLS crates:

| Crate | Locked Version | Declared SPDX Expression | Target Platform Scope |
|---|---|---|---|
| `native-tls` | `0.2.18` | `MIT OR Apache-2.0` | All (OS/platform TLS abstraction) |
| `hyper-tls` | `0.6.0` | `MIT/Apache-2.0` | All |
| `tokio-native-tls` | `0.3.1` | `MIT` | All |
| `schannel` | `0.1.30` | `MIT` | Windows (uses built-in OS Schannel) |
| `security-framework` / `-sys` | `3.7.0` / `2.17.0` | `MIT OR Apache-2.0` | macOS (uses built-in Apple Security.framework) |
| `openssl` | `0.10.82` | `Apache-2.0` | Linux / non-Apple Unix |
| `openssl-sys` | `0.9.118` | `MIT` | Linux / non-Apple Unix (links system `libssl`/`libcrypto`) |
| `openssl-probe` | `0.2.2` | `MIT/Apache-2.0` | Linux / non-Apple Unix |
| `openssl-macros` | `0.1.1` | `MIT/Apache-2.0` | Linux / non-Apple Unix |
| `foreign-types` / `-shared` | `0.3.2` / `0.1.1` | `MIT/Apache-2.0` | Linux / non-Apple Unix |
| `pkg-config` / `vcpkg` *(build)* | `0.3.34` / `0.2.15` | `MIT OR Apache-2.0` | Build-time library discovery |

- **Windows & macOS binaries** do **not** link OpenSSL; they invoke the operating system's native TLS stack (`Schannel` on Windows, `Security.framework` on macOS).
- **Linux binaries** dynamically link the host system's OpenSSL shared libraries (`libssl` / `libcrypto`) by default (`vendored` OpenSSL is not enabled). OpenSSL 3.0+ is licensed under the Apache License 2.0 (`https://www.openssl.org/source/license.html`). If a user links against legacy OpenSSL 1.1.1 on an older host distribution, This product includes software developed by the OpenSSL Project for use in the OpenSSL Toolkit (`http://www.openssl.org/`) and cryptographic software written by Eric Young (`eay@cryptsoft.com`).

---

## 2. Attribution Notices for Binary Redistribution

### 2.1 `encoding_rs` (`0.8.44`) — Mozilla Foundation & WHATWG (`BSD-3-Clause`)

`encoding_rs` is copyright Mozilla Foundation (`Apache-2.0 OR MIT`) and incorporates data derived from the WHATWG Encoding Standard under the BSD 3-Clause License:

```text
Copyright © WHATWG (Apple, Google, Mozilla, Microsoft).

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### 2.2 `subtle` (`2.6.1`) — `BSD-3-Clause`

```text
Copyright (c) 2016-2018 Isis Agora Lovecruft, Henry de Valence. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.
3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.
```

### 2.3 `ring` (`0.17.14`), `rustls-webpki` (`0.103.17`), `untrusted` (`0.9.0`) — `ISC` & `Apache-2.0`

`ring`, `rustls-webpki`, and `untrusted` include code under the ISC License (Copyright 2015–2025 Brian Smith) and BoringSSL-derived code under the Apache License, Version 2.0 (`http://www.apache.org/licenses/LICENSE-2.0`):

```text
Copyright 2015-2025 Brian Smith.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY
SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION
OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN
CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

### 2.4 ICU4X (`icu_*` `2.4.0`) & Unicode Crates (`unicode-ident`, `unicode-normalization`) — `Unicode-3.0`

```text
UNICODE LICENSE V3 — COPYRIGHT AND PERMISSION NOTICE
Copyright © 2020-2024 Unicode, Inc.
Portions of ICU4X may have been adapted from ICU4C and/or ICU4J.
ICU 1.8.1 to ICU 57.1 © 1995-2016 International Business Machines Corporation and others.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.
```

### 2.5 `zlib-rs` (`0.6.9`), `tinyvec` (`1.13.3`), and `webpki-root-certs` (`1.0.12`)

- `zlib-rs` (Copyright Trifecta Tech Foundation / zlib contributors) and `tinyvec` (`Zlib OR Apache-2.0 OR MIT`) are used under permissive `Zlib` / `MIT` terms.
- `webpki-root-certs` (`1.0.12`, transitive fallback root data in `rustls-platform-verifier`) is licensed under `CDLA-Permissive-2.0` (Community Data License Agreement – Permissive, Version 2.0, derived from the Mozilla CA Certificate Program).

### 2.6 Apache License 2.0 Components

Components licensed under the Apache License, Version 2.0 (`http://www.apache.org/licenses/LICENSE-2.0`) include `moka` (concurrent cache structures adapted in part from Caffeine, Apache-2.0), `rmcp`, `reqwest`, `rustls-platform-verifier`, `openssl` (Linux Rust bindings), `ring` (BoringSSL portions), and optional `Apache-2.0` dual-licensed crates.

---

## 3. Clean-Room Implementation & Reference Credits

- `korea-egroup-mcp` is an independent clean-room Rust implementation written from scratch against official `data.go.kr`, KFTC `.docx` / Swagger, OpenDART, and Model Context Protocol specifications.
- Public Korean MCP projects [`dolseom/gongsi-mcp`](https://github.com/dolseom/gongsi-mcp) and [`YoungsoonLee/korea-data-mcp`](https://github.com/YoungsoonLee/korea-data-mcp) were consulted solely as community references for public API coverage comparison and Korean/English README presentation structure. Zero source code, schemas, or assets were copied or forked.

---

## 4. Upstream Public API & Data Terms Separation

- **No Official Affiliation**: `korea-egroup-mcp` is an independent open-source software project and is **not** affiliated with, endorsed by, or operated by the Korea Fair Trade Commission (KFTC / 공정거래위원회), the Ministry of the Interior and Safety (`data.go.kr` / 행정안전부 공공데이터포털), or the Financial Supervisory Service (FSS / 금융감독원 OpenDART).
- **Zero Bundled Public Data**: This repository contains **zero** real KFTC or OpenDART corporate disclosure records; all test fixtures under `tests/fixtures/` are 100% synthetic.
- **Data Terms**: The MIT License covers the `korea-egroup-mcp` software code only. Any data retrieved at runtime by end users using their own `data.go.kr` or OpenDART API keys remains subject to the respective upstream terms of use documented in [docs/OFFICIAL_API_TERMS.md](docs/OFFICIAL_API_TERMS.md) (including KFTC source attribution requirements under the Act on Promotion of the Provision and Use of Public Data and FSS OpenDART terms).
