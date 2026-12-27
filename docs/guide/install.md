# Install

Ownership Engine runs on your own computer. The one-command scripts are PowerShell and written for **Windows 10 or 11**; on macOS or Linux use the [Docker-only way](#docker-only-any-system) below, or the commands in the [command reference](../how-to-run.md) one by one.

## What you need

| Tool | Why | Get it |
| --- | --- | --- |
| **Git** | to download the code | <https://git-scm.com/download/win> |
| **Docker Desktop** | runs the PostgreSQL database (and nothing else, unless you choose the Docker-only way) | <https://www.docker.com/products/docker-desktop/> |
| **Rust** 1.88 or later | builds `oe`, the program that downloads, loads and serves | <https://rustup.rs> (on Windows it asks for the Visual Studio C++ build tools: install "Desktop development with C++", then run rustup again) |
| **Node.js** 22.12 or later | builds the web app and the browser extension | <https://nodejs.org> (the LTS version) |
| **About 2 GB of disk** for a first `-Quick` run; plan for ~100 GB if you load the full 10-year history, fund data sets, and local backups | | |

Check them in a new PowerShell window:

```powershell
git --version
docker --version
cargo --version     # 1.88 or later
node --version      # v22.12 or later
```

Start Docker Desktop once by hand after installing it and accept its terms; the scripts start it themselves after that.

## Get the code

```powershell
git clone https://github.com/MaxMil45/Ownership.git
cd Ownership
```

## Your SEC contact line

The SEC asks every program that downloads from it to say who is asking: a name and an email address. No account or key is needed. Put one line in a file named `.env` in the `Ownership` folder (git never commits it):

```powershell
Set-Content .env '$env:OE_USER_AGENT = "Your Name your.email@example.com"'
```

Use your real name and email; the SEC may block programs that do not identify themselves. `oe` keeps to the SEC's limit of 8 requests a second on its own.

That is all. Go on to the [first run](first-run.md).

## Docker-only (any system)

With only Docker installed (no Rust, no Node), one command builds an image holding `oe` and the web app, and starts the database, the API and the app:

```powershell
docker compose -f docker/compose.yaml --profile app up -d --build
docker compose -f docker/compose.yaml logs app      # prints the sign-in link
```

Then run each `oe` command inside the container (`docker compose -f docker/compose.yaml exec app oe <command>`); the [command reference](../how-to-run.md#with-docker-only-no-rust-or-node-on-this-computer) shows the first few. The PowerShell scripts below are not in the image.

## Prebuilt `oe`

There is no release yet, so for now build `oe` from the source as above. Once there is one, [GitHub Releases](https://github.com/MaxMil45/Ownership/releases) will carry `oe` for Windows, macOS (Apple Silicon and Intel) and Linux (x86_64 and ARM64) with a `SHA256SUMS.txt`. These are the command-line program only; the web app needs the source (or the Docker-only way).
