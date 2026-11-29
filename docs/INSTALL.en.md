# Installation and MCP setup

[Repository overview](../README.en.md) · [한국어](INSTALL.md)

Use a [GitHub release binary](#github-release-binaries) to install without a compiler. If you already have the Rust toolchain, use [Cargo](#install-with-cargo).

## GitHub release binaries

From the [v0.1.0 release](https://github.com/kyu7002/korea-egroup-mcp/releases/tag/v0.1.0), download the archive for your OS and CPU architecture and [`SHA256SUMS.txt`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/SHA256SUMS.txt) into the same directory.

| OS | Architecture | Direct download |
| --- | --- | --- |
| Windows | x64 | [`x86_64-pc-windows-msvc.zip`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | ARM64 | [`aarch64-pc-windows-msvc.zip`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-aarch64-pc-windows-msvc.zip) |
| macOS | Apple Silicon | [`aarch64-apple-darwin.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel | [`x86_64-apple-darwin.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux (GNU) | x64 | [`x86_64-unknown-linux-gnu.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux (GNU) | ARM64 | [`aarch64-unknown-linux-gnu.tar.gz`](https://github.com/kyu7002/korea-egroup-mcp/releases/download/v0.1.0/korea-egroup-mcp-v0.1.0-aarch64-unknown-linux-gnu.tar.gz) |

Linux binaries target GNU/glibc. The published `v0.1.0` Linux (x64 and ARM64) binaries reference `GLIBC_2.34` and `OPENSSL_3.0.0` (`libssl.so.3` and `libcrypto.so.3`), and live HTTPS calls require system CA certificates (`ca-certificates`). The x64 release binary was verified in clean minimal environments on AlmaLinux 9 (`glibc 2.34`), Ubuntu 22.04+ (`glibc 2.35+`), and Debian 12+ (`glibc 2.36+` with `libssl3` installed), and does not run on Ubuntu 20.04 (`glibc 2.31`); see [compatibility](COMPATIBILITY.md). For `libssl.so.3` or `GLIBC_*` errors, check your system libraries or see the [source build](#build-from-source) prerequisites.

Run the following commands in the download directory. They extract the archive once the checksum matches. Substitute your actual archive name for a different architecture. On Windows, also update the directory name on the last line.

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

Place the extracted executable in a directory on your PATH or run it by absolute path. You can also use an absolute executable path in your MCP client.

## Install with Cargo

Build and install version 0.1.0 from crates.io. See [the version metadata](https://crates.io/api/v1/crates/korea-egroup-mcp/0.1.0). You need Rust 1.88 or later (edition 2024) and your platform's linker and build tools. Use the MSVC toolchain on Windows or Xcode Command Line Tools on macOS. On Linux, install a C toolchain, OpenSSL development headers, and `pkg-config`.

```bash
# Debian / Ubuntu
sudo apt-get install pkg-config libssl-dev ca-certificates

# Fedora
sudo dnf install pkgconf-pkg-config openssl-devel ca-certificates
```

```bash
cargo install korea-egroup-mcp --version 0.1.0 --locked
```

Check that Cargo's `bin` directory (by default `~/.cargo/bin`) is on your PATH.

## Build from source

Run these commands in the public repository's `v0.1.0` source directory. The first builds an executable under `target/release/`. The second installs it into Cargo's `bin` directory. Build prerequisites are the same as for the Cargo install.

```bash
cargo build --release --locked
cargo install --path . --locked
```

## Offline check

If the executable is on your PATH, run both commands below. Otherwise, replace the command name in each line with the absolute executable path. Neither command needs an API key. The operation list reports `"count": 16`.

```bash
korea-egroup-mcp --version
korea-egroup-mcp operations --format json
```

## API keys for live requests

| Environment variable | Purpose |
| --- | --- |
| `EGROUP_API_KEY` | Public Data Portal key for KFTC. Falls back to `DATA_GO_KR_API_KEY` when unset. |
| `DART_API_KEY` | Key for live OpenDART lookups. Falls back to `OPENDART_API_KEY` when unset. |
| `EGROUP_CACHE_DIR` | Optional relative disk cache path inside the working directory. Disk caching is off by default. |

Obtain access to each KFTC dataset through the [Public Data Portal](https://www.data.go.kr/). The server accepts the decoded or percent-encoded key issued by the portal. Get a separate key for [OpenDART](https://opendart.fss.or.kr/). Installation, operation listing, and offline joins work without keys.

The program reads keys from its process environment. It does not load `.env` files or accept keys in CLI or MCP tool arguments. The following placeholders show the shell syntax. Use your secret manager to inject real values so they stay out of shell history and shared files.

```powershell
$env:EGROUP_API_KEY = '<KFTC_API_KEY>'
# $env:DART_API_KEY = '<OPENDART_API_KEY>'
```

```bash
export EGROUP_API_KEY='<KFTC_API_KEY>'
# export DART_API_KEY='<OPENDART_API_KEY>'
```

## Connect an MCP client

The local stdio launch command is `korea-egroup-mcp mcp`. The examples follow the clients' official documentation. See [compatibility](COMPATIBILITY.md) for released-binary checks and the scope of client verification.

For file-based joins or disk caching, check the server's working directory. Replace the example paths with your own. If the client cannot resolve the executable on PATH, set `command` to its absolute path. Windows JSON can use a path such as `"C:/tools/korea-egroup-mcp.exe"`.

### Google Antigravity CLI

Add the entry to the existing `mcpServers` map in the project's `.agents/mcp_config.json`, then check `/mcp` in `agy`. Configure the client to pass environment variables to the server for live calls. If you need to supply values in `env`, keep them out of shared project files. [Google Antigravity CLI MCP documentation](https://antigravity.google/docs/cli/mcp/)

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

Add this entry to `.codex/config.toml` in a trusted project. `env_vars` forwards variables from the environment that launched the client. Check the registration with `codex mcp list`. [Codex MCP documentation](https://developers.openai.com/codex/mcp)

```toml
[mcp_servers.korea_egroup_mcp]
command = "korea-egroup-mcp"
args = ["mcp"]
cwd = "/absolute/path/to/workspace"
env_vars = ["EGROUP_API_KEY", "DATA_GO_KR_API_KEY", "DART_API_KEY", "OPENDART_API_KEY"]
```

### Anthropic Claude Code

Run the following in the terminal for your project. The default is local scope for that project. You can also check `/mcp` in a session. [Claude Code MCP documentation](https://code.claude.com/docs/en/mcp)

```bash
claude mcp add --transport stdio korea-egroup-mcp -- korea-egroup-mcp mcp
claude mcp list
```

To use the project's `.mcp.json`, you can reference the process environment as shown below. Omit `env` for offline use.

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

## Official MCP Registry

The [`io.github.kyu7002/korea-egroup-mcp` version `0.1.0` entry](https://registry.modelcontextprotocol.io/v0.1/servers/io.github.kyu7002%2Fkorea-egroup-mcp/versions/0.1.0) describes the Cargo package and its stdio launch argument, `mcp`. The entry provides discovery metadata. Depending on the client, you may still need to install and configure the server as shown above. The published `0.1.0` Registry entry still marks `EGROUP_API_KEY` as required, although launching the server and using its offline features require no keys. The repository's candidate manifest (`server.json`) marks both `EGROUP_API_KEY` and `DART_API_KEY` as optional secrets at launch for the next Registry publication and records that `EGROUP_API_KEY` is required for live `egroup_get_public_ym` and `egroup_query` calls.
