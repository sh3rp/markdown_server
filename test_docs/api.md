# API Reference

## Endpoints

### GET /

Returns the index page listing all markdown files with descriptions and links.

### GET /{path}

Serves a markdown file as HTML. The path is relative to the served directory.

## Response Format

All responses are `text/html` with UTF-8 encoding.

## Security

Directory traversal is prevented — requests for paths outside the served directory return 403.

## Error Handling

| Status | Description |
|--------|-------------|
| 200 | Success |
| 403 | Access denied (directory traversal) |
| 404 | File not found |
| 500 | Internal server error |
