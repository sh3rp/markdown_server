# User Guide

This guide covers the basics of using the markdown server.

## Installation

Simply run the binary with the directory you want to serve:

```bash
./markdown_server --directory ./my-docs
```

## Command Line Options

| Option | Description | Default |
|--------|-------------|---------|
| `-d, --directory` | Directory containing markdown files | `.` |
| `-p, --port` | Port to serve on | `8080` |
| `-h, --host` | Host to bind to | `127.0.0.1` |
| `-D, --dialect` | Markdown dialect (`commonmark` or `gfm`) | `commonmark` |

## Usage Examples

Serve a specific directory:

```bash
./markdown_server -d /path/to/docs
```

Serve with GFM support:

```bash
./markdown_server -d ./docs -D gfm -p 3000
```

## Notes

- Only `.md`, `.markdown`, `.mdown`, `.mkd`, `.mkdn`, `.mdwn`, and `.mdtxt` files are served
- ~~Strikethrough~~ syntax works with GFM
- Tables are supported in both dialects
