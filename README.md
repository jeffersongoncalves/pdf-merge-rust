![pdf-merge-rust](banners/pdf-merge-rust.png)

# pdf-merge-rust

Merge PDF files into one from the command line. One native `pypdfmerge` binary, built on [lopdf](https://github.com/J-F-Liu/lopdf): no Python, no system libraries.

```console
> pypdfmerge a.pdf b.pdf c.pdf
merged.pdf (12 pages, 48213 bytes)
```

It replaces [pypdf-merge-cli](https://github.com/jeffersongoncalves/pypdf-merge-cli), the Python version: same command, no runtime to install. If you have it, run `pip uninstall pypdf-merge-cli` first so the two `pypdfmerge` commands don't clash.

## Install

**Scoop**

```console
scoop bucket add pdf-merge-rust https://github.com/jeffersongoncalves/pdf-merge-rust
scoop install pdf-merge-rust
```

**winget**

```console
winget install JeffersonGoncalves.PdfMergeRust
```

**Cargo**

```console
cargo install jeffersongoncalves-pdf-merge-rust
```

**Download**: grab the archive for your machine from [Releases](https://github.com/jeffersongoncalves/pdf-merge-rust/releases) (`x86_64-pc-windows-msvc` for most PCs, `aarch64-pc-windows-msvc` for ARM) and put `pypdfmerge.exe` in a folder on your `PATH`. Linux (static musl) and macOS builds are there too.

## Usage

```text
pypdfmerge [OPTIONS] <PDFS>...
```

```console
pypdfmerge a.pdf b.pdf c.pdf                  # writes merged.pdf
pypdfmerge a.pdf b.pdf -o combined.pdf        # explicit output path
```

| Argument | Required | Description |
|---|---|---|
| `pdfs` | yes | PDF files to merge, in order |
| `-o`, `--output` | no | Output PDF path (default: `merged.pdf`) |

On success it prints the output path, page count and file size:

```text
merged.pdf (12 pages, 48213 bytes)
```

Pages keep their size, rotation and resources. Bookmarks (outlines) of each input file are kept, appended in order at the top level, like pypdf.

### Exit codes

| Code | |
|------|--|
| 0 | success |
| 1 | an input file does not exist (`error: not found: ...`), cannot be read as a PDF, or the output cannot be written |
| 2 | usage error (no input files, unknown option) |

## Development

```console
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release      # target/release/pypdfmerge(.exe)
```

Releases: bump `version` in `Cargo.toml`, commit, then push a tag with the same version (`git tag 0.2.0 && git push origin 0.2.0`). The workflow builds every target, publishes the release with all archives, and updates the Scoop manifest.

## License

MIT. See [LICENSE.md](LICENSE.md). The merge logic is adapted from lopdf's merge example by Junfeng Liu and contributors, also MIT.
