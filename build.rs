use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

fn mime_for(path: &Path) -> &'static str {
    // Vite also emits the fonts and images the page references; an image served
    // as octet-stream is not reliably decoded (SVG never is).
    match path.extension().and_then(|s| s.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("png") => "image/png",
        Some("svg") => "image/svg+xml",
        Some("json" | "map") => "application/json",
        _ => "application/octet-stream",
    }
}

/// Code and styles ship compressed only: every browser takes gzip, and the pages that name
/// them stay plain. Returns the packed copy to embed, or nothing for formats already packed.
fn packed(path: &Path, out: &Path) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let text = matches!(path.extension().and_then(|s| s.to_str()), Some("js" | "css" | "svg"));
    let Some(name) = path.file_name().filter(|_| text) else {
        return Ok(None);
    };
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&fs::read(path)?)?;
    let target = out.join(name);
    fs::write(&target, encoder.finish()?)?;
    Ok(Some(target))
}

fn collect_assets(root: &Path) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let mut paths = vec![root.join("index.html")];
    let design = root.join("design.html");
    if design.exists() {
        paths.push(design);
    }
    for entry in fs::read_dir(root.join("assets"))? {
        let path = entry?.path();
        if path.is_file() {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new("web/dist");
    println!("cargo:rerun-if-changed=web/dist");
    if !root.join("index.html").exists() {
        return Err("Build the UI first: npm ci && npm run build".into());
    }
    let out = PathBuf::from(env::var("OUT_DIR")?);
    let gz = out.join("gz");
    if gz.exists() {
        fs::remove_dir_all(&gz)?;
    }
    fs::create_dir_all(&gz)?;
    // Route, bytes, MIME type, and whether the bytes are gzipped.
    let mut code = String::from("const WEB_ASSETS: &[(&str, &[u8], &str, bool)] = &[\n");
    for path in collect_assets(root)? {
        let relative = path.strip_prefix(root)?.to_str().ok_or("non-utf8 asset path")?;
        let route = match relative {
            "index.html" => "/".into(),
            "design.html" => "/design".into(),
            _ => format!("/{relative}"),
        };
        let mime = mime_for(&path);
        let small = packed(&path, &gz)?;
        let gzipped = small.is_some();
        code.push_str(&format!(
            "({route:?}, include_bytes!({:?}), {mime:?}, {gzipped}),\n",
            fs::canonicalize(small.unwrap_or(path))?
        ));
    }
    code.push_str("];\n");
    fs::write(out.join("web_assets.rs"), code)?;
    Ok(())
}
