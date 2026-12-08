use std::{
    env, fs,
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
    let mut code = String::from("const WEB_ASSETS: &[(&str, &[u8], &str)] = &[\n");
    for path in collect_assets(root)? {
        let relative = path.strip_prefix(root)?.to_str().ok_or("non-utf8 asset path")?;
        let route = match relative {
            "index.html" => "/".into(),
            "design.html" => "/design".into(),
            _ => format!("/{relative}"),
        };
        let mime = mime_for(&path);
        code.push_str(&format!(
            "({route:?}, include_bytes!({:?}), {mime:?}),\n",
            fs::canonicalize(path)?
        ));
    }
    code.push_str("];\n");
    fs::write(Path::new(&env::var("OUT_DIR")?).join("web_assets.rs"), code)?;
    Ok(())
}
