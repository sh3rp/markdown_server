# Welcome to the Demo

This is a demo markdown server built with Rust. It serves markdown files as HTML on the fly.

## Features

- **CommonMark** and **GFM** support
- Auto-generated index with descriptions
- Directory traversal protection
- Clean, responsive HTML output

## Getting Started

1. Clone the repository
2. Run `cargo build --release`
3. Serve your markdown directory:

```bash
./target/release/markdown_server -d ./docs -p 8080
```

## Supported Extensions

- Strikethrough
- Tables
- Task lists
- Autolinks
- Header IDs

## License

MIT
