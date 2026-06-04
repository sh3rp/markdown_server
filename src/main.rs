use actix_web::{
    get, middleware, web, App, HttpResponse, HttpServer, Responder,
};
use clap::Parser;
use comrak::{
    parse_document,
    Arena,
    nodes::{AstNode, NodeValue},
    Options,
};
use serde::Serialize;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// A markdown file server that converts markdown to HTML on the fly
#[derive(Parser, Debug)]
#[command(name = "markdown_server")]
#[command(about = "Serves markdown files as HTML with an auto-generated index")]
struct Args {
    /// Directory containing markdown files
    #[arg(short = 'd', long, default_value = ".")]
    directory: PathBuf,

    /// Port to serve on
    #[arg(short = 'p', long, default_value = "8080")]
    port: u16,

    /// Host to bind to
    #[arg(short = 'H', long, default_value = "127.0.0.1")]
    host: String,

    /// Markdown dialect: commonmark or gfm
    #[arg(short = 'D', long, default_value = "commonmark")]
    dialect: Dialect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialect {
    CommonMark,
    Gfm,
}

impl std::str::FromStr for Dialect {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "commonmark" | "common" | "cm" => Ok(Dialect::CommonMark),
            "gfm" | "github" | "gh" => Ok(Dialect::Gfm),
            _ => Err(format!(
                "Unknown dialect '{}'. Use 'commonmark' or 'gfm'.",
                s
            )),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct MarkdownFileInfo {
    /// The relative path to the file
    path: String,
    /// A human-readable title (from heading or filename)
    title: String,
    /// A short description extracted from the first paragraph or heading
    description: String,
    /// File modification time
    modified: String,
    /// File size in bytes
    size: u64,
}

/// Extracts a title from the markdown AST.
/// Priority: first H1 > first H2 > first H3 > filename without extension.
fn extract_title(content: &str, filename: &str) -> String {
    let arena = Arena::new();
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;

    let root = parse_document(&arena, content, &options);

    for node in root.descendants() {
        let data = node.data.borrow();
        if let NodeValue::Heading(ref h) = data.value {
            if h.level <= 3 {
                // Collect text content from this heading
                let mut title = String::new();
                collect_text(node, &mut title);
                return title.trim().to_string();
            }
        }
        drop(data);
    }

    // Fallback: use filename without extension
    Path::new(filename)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Untitled".to_string())
}

/// Recursively collects text content from an AST node and its children
fn collect_text<'a>(node: &'a AstNode<'a>, text: &mut String) {
    let node_ref = node.data.borrow();
    if let NodeValue::Text(ref t) = node_ref.value {
        text.push_str(t);
    }
    drop(node_ref);

    for child in node.children() {
        collect_text(child, text);
    }
}

/// Extracts a short description from the markdown content.
/// Uses the first paragraph text, or first few sentences of the document.
fn extract_description(content: &str, max_chars: usize) -> String {
    let arena = Arena::new();
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;

    let root = parse_document(&arena, content, &options);

    let mut in_paragraph = false;
    let mut description = String::new();
    let mut found_non_empty = false;

    for node in root.descendants() {
        let node_ref = node.data.borrow();
        match &node_ref.value {
            NodeValue::Paragraph => {
                in_paragraph = true;
            }
            NodeValue::Heading { .. } => {
                // Skip headings for description
            }
            _ => {}
        }

        if in_paragraph {
            if let NodeValue::Text(ref t) = node_ref.value {
                description.push_str(t);
                if description.len() > max_chars {
                    break;
                }
                if !t.trim().is_empty() {
                    found_non_empty = true;
                }
            }
        }

        // End of paragraph: last child of paragraph node
        if in_paragraph {
            let is_last_child = node.parent().map_or(true, |p| {
                p.children().last().map_or(false, |last| node.same_node(last))
            });
            if is_last_child && !node.next_sibling().is_some() {
                in_paragraph = false;
                if found_non_empty {
                    break;
                }
            }
        }
    }

    // Clean up: collapse whitespace and trim
    let cleaned = collapse_whitespace(&description);
    if cleaned.is_empty() {
        "No description available.".to_string()
    } else {
        cleaned
    }
}

/// Collapse multiple whitespace characters into single spaces
fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<&str>>().join(" ")
}

/// Scans a directory for markdown files and builds metadata
async fn scan_directory(dir: &Path) -> Result<Vec<MarkdownFileInfo>, String> {
    let mut files: BTreeMap<String, MarkdownFileInfo> = BTreeMap::new();

    let entries: Vec<_> = WalkDir::new(dir)
        .follow_links(true)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_type().is_file()
                && e.path()
                    .extension()
                    .map(|ext| {
                        matches!(
                            ext.to_string_lossy().as_ref(),
                            "md" | "markdown" | "mdown" | "mkd" | "mkdn" | "mdwn" | "mdtxt"
                        )
                    })
                    .unwrap_or(false)
        })
        .collect();

    // Process files sequentially to avoid too many concurrent file reads
    for entry in entries {
        let entry_path = entry.path().to_path_buf();
        let content = match fs::read_to_string(&entry_path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("Warning: Failed to read {}: {}", entry_path.display(), e);
                continue;
            }
        };

        let rel_path = match entry_path.strip_prefix(dir) {
            Ok(p) => p.to_string_lossy().replace('\\', "/"),
            Err(e) => {
                eprintln!("Warning: Failed to strip prefix for {}: {}", entry_path.display(), e);
                continue;
            }
        };

        let filename = entry_path
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("Untitled");

        let title = extract_title(&content, filename);
        let description = extract_description(&content, 200);

        let metadata = match entry_path.metadata() {
            Ok(m) => m,
            Err(e) => {
                eprintln!("Warning: Failed to get metadata for {}: {}", entry_path.display(), e);
                continue;
            }
        };

        let size = metadata.len();

        // Try to get actual modification time
        let modified = metadata
            .modified()
            .ok()
            .and_then(|t| {
                Some(
                    chrono::DateTime::<chrono::Utc>::from(t)
                        .format("%Y-%m-%d %H:%M:%S UTC")
                        .to_string(),
                )
            })
            .unwrap_or_else(|| "Unknown".to_string());

        let info = MarkdownFileInfo {
            path: rel_path,
            title,
            description,
            modified,
            size,
        };

        files.insert(info.path.clone(), info);
    }

    Ok(files.into_values().collect())
}

/// Converts markdown content to HTML using the selected dialect
fn render_markdown(content: &str, dialect: Dialect) -> String {
    let mut options = Options::default();

    // Common extensions for both dialects
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.header_ids = Some("user-content-".to_string());
    options.render.unsafe_ = true; // Allow raw HTML in markdown

    if dialect == Dialect::Gfm {
        options.render.github_pre_lang = true;
    }

    comrak::markdown_to_html(content, &options)
}

/// Shared state for the server
struct AppState {
    markdown_files: Vec<MarkdownFileInfo>,
    dialect: Dialect,
    base_dir: PathBuf,
}

/// Index page handler - lists all markdown files with links and descriptions
#[get("/")]
async fn index(data: web::Data<AppState>) -> impl Responder {
    let files = &data.markdown_files;
    let dialect = data.dialect;

    let file_links: Vec<String> = files
        .iter()
        .map(|f| {
            let encoded_path = percent_encoding::utf8_percent_encode(
                &f.path,
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string();
            format!(
                r#"
        <div class="file-entry">
            <h3><a href="/{encoded_path}">{title}</a></h3>
            <p class="description">{desc}</p>
            <p class="meta">
                <span class="path">{path}</span>
                <span class="size">{size} bytes</span>
                <span class="modified">{modified}</span>
            </p>
        </div>"#,
                title = html_escape(&f.title),
                desc = html_escape(&f.description),
                encoded_path = encoded_path,
                path = html_escape(&f.path),
                size = f.size,
                modified = f.modified,
            )
        })
        .collect();

    let files_html = file_links.join("\n");

    let dialect_str = match dialect {
        Dialect::CommonMark => "CommonMark",
        Dialect::Gfm => "GitHub Flavored Markdown (GFM)",
    };

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Markdown Files</title>
    <style>
        * {{ margin: 0; padding: 0; box-sizing: border-box; }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Oxygen, Ubuntu, sans-serif;
            line-height: 1.6;
            color: #333;
            background: #f5f5f5;
            padding: 2rem;
        }}
        .container {{
            max-width: 900px;
            margin: 0 auto;
        }}
        h1 {{
            margin-bottom: 0.5rem;
            color: #1a1a2e;
        }}
        .subtitle {{
            color: #666;
            margin-bottom: 2rem;
        }}
        .file-entry {{
            background: white;
            border-radius: 8px;
            padding: 1.5rem;
            margin-bottom: 1rem;
            box-shadow: 0 2px 4px rgba(0,0,0,0.1);
            transition: box-shadow 0.2s;
        }}
        .file-entry:hover {{
            box-shadow: 0 4px 12px rgba(0,0,0,0.15);
        }}
        .file-entry h3 {{
            margin-bottom: 0.5rem;
        }}
        .file-entry h3 a {{
            color: #2563eb;
            text-decoration: none;
        }}
        .file-entry h3 a:hover {{
            text-decoration: underline;
        }}
        .description {{
            color: #555;
            margin-bottom: 0.75rem;
        }}
        .meta {{
            font-size: 0.85rem;
            color: #888;
        }}
        .meta span {{
            margin-right: 1rem;
        }}
        .path {{
            font-family: monospace;
            background: #eee;
            padding: 2px 6px;
            border-radius: 3px;
        }}
        .stats {{
            margin-bottom: 1.5rem;
            padding: 1rem;
            background: white;
            border-radius: 8px;
            box-shadow: 0 2px 4px rgba(0,0,0,0.1);
        }}
    </style>
</head>
<body>
    <div class="container">
        <h1>📝 Markdown Files</h1>
        <p class="subtitle">
            {count} files served with {dialect} rendering
        </p>
        <div class="stats">
            <strong>Directory:</strong> {dir}<br>
            <strong>Dialect:</strong> {dialect}
        </div>
        {files}
    </div>
</body>
</html>"#,
        count = files.len(),
        dialect = dialect_str,
        dir = data.base_dir.display(),
        files = files_html,
    );

    HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        .body(html)
}

/// Serves a single markdown file as HTML
#[get("/{path:.+}")]
async fn serve_file(
    data: web::Data<AppState>,
    path: web::Path<String>,
) -> impl Responder {
    let file_path = path.into_inner();
    let full_path = data.base_dir.join(&file_path);

    // Security: prevent directory traversal
    if !full_path.starts_with(&data.base_dir) {
        return HttpResponse::Forbidden().body("Access denied: directory traversal not allowed.");
    }

    if !full_path.exists() {
        return HttpResponse::NotFound().body("File not found.");
    }

    let content = match fs::read_to_string(&full_path) {
        Ok(c) => c,
        Err(e) => {
            return HttpResponse::InternalServerError().body(format!("Error reading file: {}", e));
        }
    };

    let rendered_html = render_markdown(&content, data.dialect);
    let title = extract_title(
        &content,
        file_path.split('/').last().unwrap_or("Untitled"),
    );

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>{title} - Markdown</title>
    <style>
        * {{ margin: 0; padding: 0; box-sizing: border-box; }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Oxygen, Ubuntu, sans-serif;
            line-height: 1.7;
            color: #333;
            background: #fff;
            padding: 2rem;
            max-width: 800px;
            margin: 0 auto;
        }}
        a {{ color: #2563eb; }}
        a:hover {{ text-decoration: underline; }}
        pre {{
            background: #f6f8fa;
            padding: 1rem;
            border-radius: 6px;
            overflow-x: auto;
        }}
        code {{
            font-family: 'SF Mono', Monaco, 'Cascadia Code', monospace;
            font-size: 0.9em;
        }}
        :not(pre) > code {{
            background: #f0f0f0;
            padding: 2px 6px;
            border-radius: 3px;
        }}
        table {{
            border-collapse: collapse;
            width: 100%;
            margin: 1rem 0;
        }}
        th, td {{
            border: 1px solid #ddd;
            padding: 8px 12px;
            text-align: left;
        }}
        th {{
            background: #f6f8fa;
        }}
        blockquote {{
            border-left: 4px solid #ddd;
            padding-left: 1rem;
            margin: 1rem 0;
            color: #666;
        }}
        img {{ max-width: 100%; height: auto; }}
        hr {{
            border: none;
            border-top: 1px solid #ddd;
            margin: 2rem 0;
        }}
        h1, h2, h3, h4, h5, h6 {{
            margin-top: 1.5rem;
            margin-bottom: 0.75rem;
        }}
        p {{ margin-bottom: 1rem; }}
        ul, ol {{ margin-bottom: 1rem; padding-left: 2rem; }}
        li {{ margin-bottom: 0.25rem; }}
        del {{ text-decoration: line-through; color: #666; }}
        .back-link {{
            display: inline-block;
            margin-bottom: 1.5rem;
            color: #2563eb;
            text-decoration: none;
        }}
        .back-link:hover {{ text-decoration: underline; }}
    </style>
</head>
<body>
    <a href="/" class="back-link">← Back to Index</a>
    {content}
</body>
</html>"#,
        title = html_escape(&title),
        content = rendered_html,
    );

    HttpResponse::Ok()
        .content_type("text/html; charset=utf-8")
        .body(html)
}

/// Simple HTML escape helper
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let args = Args::parse();

    // Resolve the directory
    let dir = if args.directory.is_absolute() {
        args.directory.clone()
    } else {
        std::env::current_dir()
            .expect("Could not determine current directory")
            .join(&args.directory)
    };

    if !dir.is_dir() {
        eprintln!("Error: '{}' is not a valid directory", dir.display());
        std::process::exit(1);
    }

    println!("📂 Scanning directory: {}", dir.display());
    let markdown_files = scan_directory(&dir)
        .await
        .expect("Failed to scan directory for markdown files");

    println!(
        "📄 Found {} markdown file(s)",
        markdown_files.len()
    );

    let dialect_str = match args.dialect {
        Dialect::CommonMark => "CommonMark",
        Dialect::Gfm => "GitHub Flavored Markdown (GFM)",
    };
    println!("🎨 Using dialect: {}", dialect_str);

    let data = web::Data::new(AppState {
        markdown_files,
        dialect: args.dialect,
        base_dir: dir,
    });

    let host = args.host;
    let port = args.port;

    println!("🚀 Starting server on http://{}:{}", host, port);
    println!("📋 Open http://{}:{} in your browser", host, port);

    HttpServer::new(move || {
        App::new()
            .app_data(data.clone())
            .wrap(middleware::Logger::default())
            .service(index)
            .service(serve_file)
    })
    .bind((host, port))?
    .run()
    .await
}
