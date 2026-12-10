//! Read-only preview of the image, document and source files an agent names on
//! its terminal. Nothing here runs unless the dashboard asks about one path: a stat to
//! learn whether it exists, and one bounded read when it is opened. No watching,
//! no index, nothing kept.
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

/// Images and PDFs are shown as they are; HTML is served as text (rendered in a
/// sandboxed iframe) up to `HTML_LIMIT`; other documents/source up to `TEXT_LIMIT`.
const BINARY_LIMIT: u64 = 16 * 1024 * 1024;
const HTML_LIMIT: u64 = 32 * 1024 * 1024;
const TEXT_LIMIT: u64 = 2 * 1024 * 1024;

/// File metadata and size limit. Configured roots restrict all file kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kind {
    pub name: &'static str,
    pub mime: &'static str,
    pub limit: u64,
    pub guarded: bool,
}

const SOURCE: &[&str] = &[
    "rs", "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "py", "rb", "go", "java", "kt", "swift", "c", "h",
    "cc", "cpp", "hpp", "cs", "php", "sh", "bash", "zsh", "fish", "toml", "yaml", "yml", "json", "css", "scss",
    "svelte", "vue", "sql", "xml", "lua", "zig", "ex", "exs", "hs", "ml", "nix", "tf", "proto", "graphql", "gradle",
    "ini", "conf", "cfg", "diff", "patch", "log", "csv",
];

const fn image_kind(mime: &'static str) -> Kind {
    Kind {
        name: "image",
        mime,
        limit: BINARY_LIMIT,
        guarded: false,
    }
}

const fn text_kind(limit: u64, guarded: bool) -> Kind {
    Kind {
        name: "text",
        mime: "text/plain; charset=utf-8",
        limit,
        guarded,
    }
}

/// The only files served, by extension. HTML and Markdown are sent as plain text:
/// markup from a file must never run on the dashboard's origin, which can type
/// into agents.
pub fn kind(path: &Path) -> Option<Kind> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => image_kind("image/png"),
        "jpg" | "jpeg" => image_kind("image/jpeg"),
        "gif" => image_kind("image/gif"),
        "webp" => image_kind("image/webp"),
        "svg" => image_kind("image/svg+xml"),
        "pdf" => Kind {
            name: "pdf",
            mime: "application/pdf",
            limit: BINARY_LIMIT,
            guarded: false,
        },
        "html" | "htm" => text_kind(HTML_LIMIT, false),
        "md" | "markdown" | "txt" => text_kind(TEXT_LIMIT, false),
        source if SOURCE.contains(&source) => text_kind(TEXT_LIMIT, true),
        _ => return None,
    })
}

#[derive(Debug)]
pub struct Found {
    pub path: PathBuf,
    pub size: u64,
    pub kind: Kind,
    file: Option<File>,
    writable: bool,
}
impl Found {
    pub fn previewable(&self) -> bool {
        self.size <= self.kind.limit
    }
}

/// Absolute directories, separated like `PATH`, under which files may be served.
pub(crate) fn extra_roots() -> Vec<PathBuf> {
    std::env::var_os("OVERLORD_FILE_ROOTS")
        .map(|list| std::env::split_paths(&list).collect())
        .unwrap_or_default()
}

/// The existing regular file that `name` refers to when written in a terminal
/// whose working directory is `cwd`: absolute, `~/…`, or relative to `cwd`.
pub fn locate(cwd: &Path, home: Option<&Path>, name: &str) -> Option<Found> {
    if std::env::var_os("OVERLORD_FILE_ROOTS").is_none() {
        return locate_legacy(cwd, home, name);
    }
    locate_with(cwd, home, name, &extra_roots())
}

/// The existing regular file named by an absolute path under a configured root.
pub fn locate_absolute(name: &str) -> Option<Found> {
    if std::env::var_os("OVERLORD_FILE_ROOTS").is_none() {
        let path = Path::new(name);
        if !nameable(name) || !path.is_absolute() {
            return None;
        }
        return legacy_admit(path.to_path_buf(), kind(path)?, None);
    }
    locate_absolute_with(name, &extra_roots())
}

fn locate_absolute_with(name: &str, roots: &[PathBuf]) -> Option<Found> {
    let path = Path::new(name);
    if !nameable(name) || !path.is_absolute() {
        return None;
    }
    admit(path.to_path_buf(), kind(path)?, roots)
}

fn nameable(name: &str) -> bool {
    !name.is_empty() && name.len() <= 4096 && !name.contains('\0')
}

pub(crate) fn locate_with(cwd: &Path, home: Option<&Path>, name: &str, roots: &[PathBuf]) -> Option<Found> {
    if !nameable(name) {
        return None;
    }
    let asked = kind(Path::new(name))?;
    let path = match name.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None => cwd.join(name), // an absolute name replaces `cwd`
    };
    admit(path, asked, roots)
}

// Preserve upstream behavior when no roots are configured.
fn locate_legacy(cwd: &Path, home: Option<&Path>, name: &str) -> Option<Found> {
    if !nameable(name) {
        return None;
    }
    let asked = kind(Path::new(name))?;
    let path = match name.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None => cwd.join(name),
    };
    legacy_admit(path, asked, std::fs::canonicalize(cwd).ok().as_deref())
}

fn legacy_admit(path: PathBuf, asked: Kind, project: Option<&Path>) -> Option<Found> {
    let path = std::fs::canonicalize(path).ok()?;
    let actual = kind(&path).filter(|k| k.name == asked.name)?;
    if actual.guarded {
        let hidden = path.components().any(|part| {
            part.as_os_str()
                .to_str()
                .is_none_or(|name| name.starts_with('.') && name != "." && name != "..")
        });
        if hidden && !project.is_some_and(|project| path.starts_with(project)) {
            return None;
        }
    }
    let meta = std::fs::metadata(&path).ok()?;
    meta.is_file().then_some(Found {
        path,
        size: meta.len(),
        kind: actual,
        file: None,
        writable: false,
    })
}

/// Admit only names below a configured root and retain the opened file. Every
/// component is traversed without following symlinks, including after validation.
fn admit(path: PathBuf, asked: Kind, roots: &[PathBuf]) -> Option<Found> {
    let path = crate::rooted::normalized(&path)?;
    for root in roots {
        let Some(root) = crate::rooted::normalized(root) else {
            continue;
        };
        let Ok(relative) = path.strip_prefix(&root) else {
            continue;
        };
        if relative.as_os_str().is_empty() {
            continue;
        }
        let Some((file, writable)) = open_file(&root, relative) else {
            continue;
        };
        let meta = file.metadata().ok()?;
        if !meta.is_file() {
            return None;
        }
        return Some(Found {
            path,
            kind: asked,
            size: meta.len(),
            file: Some(file),
            writable,
        });
    }
    None
}

fn open_file(root: &Path, relative: &Path) -> Option<(File, bool)> {
    match crate::rooted::open(root, relative, libc::O_RDWR | libc::O_NONBLOCK) {
        Ok(file) => Some((file, true)),
        Err(_) => crate::rooted::open(root, relative, libc::O_RDONLY | libc::O_NONBLOCK)
            .ok()
            .map(|file| (file, false)),
    }
}

/// Reads from the admitted descriptor, even if its name is subsequently replaced.
pub fn read(found: &Found) -> std::io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    let Some(file) = &found.file else {
        File::open(&found.path)?
            .take(found.kind.limit + 1)
            .read_to_end(&mut bytes)?;
        return Ok((bytes.len() as u64 <= found.kind.limit).then_some(bytes));
    };
    let mut offset = 0;
    let mut chunk = [0; 8192];
    while offset <= found.kind.limit {
        let remaining = (found.kind.limit + 1 - offset).min(chunk.len() as u64) as usize;
        let n = file.read_at(&mut chunk[..remaining], offset)?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
        offset += n as u64;
    }
    Ok((bytes.len() as u64 <= found.kind.limit).then_some(bytes))
}

pub fn etag(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
    }
    for &b in bytes.iter().rev() {
        h2 ^= u64::from(b);
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
    }
    format!("\"{h1:016x}{h2:016x}-{}\"", bytes.len())
}

pub enum WriteError {
    Conflict(String),
    TooLarge,
    Invalid(String),
}

/// Overwrites an existing text file validated by `locate`, bounded by `TEXT_LIMIT`.
/// When `expected_etag` is provided and `force` is false, rejects if disk contents changed.
pub fn write(
    found: &Found,
    content: &str,
    expected_etag: Option<&str>,
    force: bool,
) -> Result<(u64, String), WriteError> {
    if found.kind.name != "text" {
        return Err(WriteError::Invalid("only text files can be edited".into()));
    }
    let bytes = content.as_bytes();
    if bytes.len() as u64 > TEXT_LIMIT {
        return Err(WriteError::TooLarge);
    }
    if !force && let Some(expected) = expected_etag {
        let current_bytes = match read(found).map_err(|e| WriteError::Invalid(e.to_string()))? {
            Some(b) => b,
            None => return Err(WriteError::TooLarge),
        };
        let current = etag(&current_bytes);
        if current != expected {
            return Err(WriteError::Conflict(current));
        }
    }
    let Some(file) = &found.file else {
        std::fs::write(&found.path, bytes).map_err(|e| WriteError::Invalid(e.to_string()))?;
        return Ok((bytes.len() as u64, etag(bytes)));
    };
    if !found.writable {
        return Err(WriteError::Invalid("file is not writable".into()));
    }
    file.write_all_at(bytes, 0)
        .map_err(|e| WriteError::Invalid(e.to_string()))?;
    file.set_len(bytes.len() as u64)
        .map_err(|e| WriteError::Invalid(e.to_string()))?;
    Ok((bytes.len() as u64, etag(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Fixture {
        root: PathBuf,
        cwd: PathBuf,
        home: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "overlord-files-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let (cwd, home) = (root.join("work"), root.join("home"));
            std::fs::create_dir_all(cwd.join("docs")).unwrap();
            std::fs::create_dir_all(home.join("shots")).unwrap();
            let (cwd, home) = (
                std::fs::canonicalize(&cwd).unwrap(),
                std::fs::canonicalize(&home).unwrap(),
            );
            Self { root, cwd, home }
        }

        fn write(&self, base: &Path, rel: &str, bytes: &[u8]) {
            let path = base.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }

        fn find(&self, name: &str) -> Option<Found> {
            locate_with(
                &self.cwd,
                Some(&self.home),
                name,
                &[self.cwd.clone(), self.home.clone()],
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn unset_roots_preserve_legacy_file_admission_and_symlinks() {
        use std::os::unix::fs::symlink;
        let f = Fixture::new();
        f.write(&f.cwd, ".local/config.json", b"project");
        f.write(&f.home, ".private/config.json", b"secret");
        f.write(&f.home, "shots/readme.txt", b"visible");
        symlink(f.home.join("shots/readme.txt"), f.cwd.join("link.txt")).unwrap();
        let find = |name| locate_legacy(&f.cwd, Some(&f.home), name);
        assert_eq!(read(&find(".local/config.json").unwrap()).unwrap().unwrap(), b"project");
        assert!(find("~/.private/config.json").is_none());
        let linked = find("link.txt").unwrap();
        assert_eq!(linked.path, f.home.join("shots/readme.txt"));
        assert_eq!(read(&linked).unwrap().unwrap(), b"visible");
        assert!(write(&linked, "updated", None, true).is_ok());
        assert_eq!(std::fs::read(f.home.join("shots/readme.txt")).unwrap(), b"updated");
    }

    #[test]
    fn configured_roots_allow_supported_files() {
        let f = Fixture::new();
        for (path, bytes) in [
            ("docs/plan.md", &b"# plan"[..]),
            ("docs/Shot 1.PNG", b"png"),
            ("page.html", b"<script>alert(1)</script>"),
            ("secret.env", b"KEY=1"),
            ("notes", b"x"),
        ] {
            f.write(&f.cwd, path, bytes);
        }
        f.write(&f.home, "shots/a.jpeg", b"jpeg");
        let plan_path = f.cwd.join("docs/plan.md");
        let plan = f.find("docs/plan.md").unwrap();
        assert_eq!(
            (plan.path.clone(), plan.size, plan.kind.name, plan.kind.mime),
            (plan_path.clone(), 6, "text", "text/plain; charset=utf-8")
        );
        assert_eq!(read(&plan).unwrap().as_deref(), Some(&b"# plan"[..]));
        assert_eq!(f.find("./docs/../docs/plan.md").unwrap().path, plan_path);
        assert_eq!(f.find(plan_path.to_str().unwrap()).unwrap().path, plan_path);
        assert_eq!(f.find("docs/Shot 1.PNG").unwrap().kind.mime, "image/png");
        assert_eq!(f.find("~/shots/a.jpeg").unwrap().path, f.home.join("shots/a.jpeg"));
        // Markup is only ever text.
        assert_eq!(f.find("page.html").unwrap().kind.mime, "text/plain; charset=utf-8");
        assert!(locate(&f.cwd, None, "~/shots/a.jpeg").is_none());
    }

    #[test]
    fn missing_and_unsupported_names_are_rejected() {
        let f = Fixture::new();
        f.write(&f.cwd, "docs/plan.md", b"# plan");
        f.write(&f.cwd, "secret.env", b"KEY=1");
        f.write(&f.cwd, "notes", b"x");
        for missing in [
            "docs/none.md",
            "docs",
            "docs/",
            "",
            "~",
            "~/none.png",
            "secret.env",
            "notes",
            "docs/plan.md\0",
            "../work/secret.env",
        ] {
            assert!(f.find(missing).is_none(), "{missing:?}");
        }
    }

    /// A home with a hidden cache directory to list as a root, and a credential beside it.
    fn rooted() -> (Fixture, [PathBuf; 1]) {
        let f = Fixture::new();
        for path in [
            ".cache/app/run.log",
            ".cache/app/sub/state.json",
            ".cache/other/run.log",
            ".ssh/config.json",
        ] {
            f.write(&f.home, path, b"x");
        }
        let root = [f.home.join(".cache/app")];
        (f, root)
    }

    #[test]
    fn guarded_files_under_a_hidden_path_are_served_only_inside_a_listed_root() {
        let (f, root) = rooted();
        std::os::unix::fs::symlink(f.home.join(".ssh/config.json"), f.home.join(".cache/app/escape.json")).unwrap();
        let find = |name: &str, roots: &[PathBuf]| locate_with(&f.cwd, Some(&f.home), name, roots);
        for inside in [
            "~/.cache/app/run.log",
            "~/.cache/app/sub/state.json",
            "~/.cache/app/sub/../run.log",
        ] {
            assert!(find(inside, &root).is_some_and(|file| file.kind.guarded), "{inside}");
            assert!(find(inside, &[]).is_none(), "{inside} without the root");
        }
        // Outside the root, a link out of the root, and a path that only passes through it.
        for outside in [
            "~/.cache/other/run.log",
            "~/.ssh/config.json",
            "~/.cache/app/escape.json",
            "~/.cache/app/../other/run.log",
        ] {
            assert!(find(outside, &root).is_none(), "{outside}");
        }
    }

    #[test]
    fn a_file_without_a_terminal_is_named_by_an_absolute_path_and_guarded_by_roots_alone() {
        let (f, root) = rooted();
        f.write(&f.cwd, "src/main.rs", b"x");
        f.write(&f.cwd, ".claude/settings.json", b"x");
        f.write(&f.home, ".cache/app/shot.png", b"x");
        std::os::unix::fs::symlink(f.home.join(".ssh/config.json"), f.home.join(".cache/app/escape.json")).unwrap();
        let at = |base: &Path, rel: &str| base.join(rel).to_str().unwrap().to_string();
        let find = |name: &str, roots: &[PathBuf]| locate_absolute_with(name, roots);
        // Inside a listed root, and where no guard applies: no hidden component, or not a guarded kind.
        assert!(find(&at(&f.home, ".cache/app/run.log"), &root).is_some());
        assert!(find(&at(&f.cwd, "src/main.rs"), &[]).is_none());
        assert!(find(&at(&f.home, ".cache/app/shot.png"), &[]).is_none());
        // A guarded kind on a hidden path: outside the root, a link out of it, or no root at all.
        // A terminal's own directory would have admitted the last one; here there is none.
        for (refused, roots) in [
            (at(&f.home, ".cache/other/run.log"), &root[..]),
            (at(&f.home, ".cache/app/escape.json"), &root[..]),
            (at(&f.home, ".cache/app/run.log"), &[][..]),
            (at(&f.cwd, ".claude/settings.json"), &[][..]),
        ] {
            assert!(find(&refused, roots).is_none(), "{refused}");
        }
        for relative in ["src/main.rs", "./src/main.rs", "~/.cache/app/run.log", "", "main.rs"] {
            assert!(find(relative, &root).is_none(), "{relative:?}");
        }
    }

    #[test]
    fn symlink_relative_and_missing_roots_admit_nothing() {
        let (f, _) = rooted();
        std::os::unix::fs::symlink(f.home.join(".cache/app"), f.home.join("linked-root")).unwrap();
        let find = |roots: &[PathBuf]| locate_with(&f.cwd, Some(&f.home), "~/.cache/app/run.log", roots);
        assert!(find(&[f.home.join("linked-root")]).is_none());
        for useless in [PathBuf::from(".cache/app"), PathBuf::new(), f.home.join(".cache/none")] {
            assert!(find(std::slice::from_ref(&useless)).is_none(), "{useless:?}");
        }
    }

    #[test]
    fn configured_roots_include_hidden_files() {
        let f = Fixture::new();
        for (base, path) in [
            (&f.cwd, "src/main.rs"),
            (&f.cwd, ".github/ci.yml"),
            (&f.cwd, ".claude/settings.json"),
            (&f.home, "other/lib.py"),
            (&f.home, ".ssh/config.json"),
            (&f.home, ".codex/auth.json"),
            (&f.home, "other/.cache/x.toml"),
        ] {
            f.write(base, path, b"x");
        }
        for found in [
            "src/main.rs",
            ".github/ci.yml",
            ".claude/settings.json",
            "~/other/lib.py",
        ] {
            let file = f.find(found).expect(found);
            assert_eq!((file.kind.name, file.kind.guarded), ("text", true), "{found}");
        }
        for allowed in ["~/.ssh/config.json", "~/.codex/auth.json", "~/other/.cache/x.toml"] {
            assert!(f.find(allowed).is_some(), "{allowed}");
        }
    }

    #[test]
    fn symlinks_are_refused_and_hidden_files_in_roots_are_allowed() {
        let f = Fixture::new();
        f.write(&f.home, ".codex/auth.json", b"x");
        // Not by a harmless-looking name either: the guard is on where the link leads.
        std::os::unix::fs::symlink(f.home.join(".codex/auth.json"), f.cwd.join("notes.txt")).unwrap();
        std::os::unix::fs::symlink(f.home.join(".codex/auth.json"), f.cwd.join("data.json")).unwrap();
        assert!(f.find("notes.txt").is_none());
        assert!(f.find("data.json").is_none());
        // Documents and images are not guarded: a screenshot may well sit in a hidden cache.
        f.write(&f.home, "other/.cache/shot.png", b"png");
        assert!(f.find("~/other/.cache/shot.png").is_some());
    }

    #[test]
    fn symlinks_and_unsupported_targets_are_refused() {
        let f = Fixture::new();
        f.write(&f.cwd, "docs/plan.md", b"# plan");
        f.write(&f.cwd, "page.html", b"<script>alert(1)</script>");
        f.write(&f.cwd, "secret.env", b"KEY=1");
        // A link is followed, but not to a file that could not be asked for by name.
        std::os::unix::fs::symlink(f.cwd.join("secret.env"), f.cwd.join("innocent.png")).unwrap();
        std::os::unix::fs::symlink(f.cwd.join("page.html"), f.cwd.join("picture.png")).unwrap();
        std::os::unix::fs::symlink(f.cwd.join("docs/plan.md"), f.cwd.join("alias.txt")).unwrap();
        std::os::unix::fs::symlink(f.cwd.join("docs"), f.cwd.join("folder.pdf")).unwrap();
        assert!(f.find("innocent.png").is_none());
        assert!(
            f.find("picture.png").is_none(),
            "an image name must not yield a document"
        );
        assert!(f.find("folder.pdf").is_none());
        assert!(f.find("alias.txt").is_none());
    }

    #[test]
    fn preview_size_limits() {
        let f = Fixture::new();
        // Larger than a preview: reported, never read.
        let big = f.cwd.join("big.txt");
        std::fs::write(&big, vec![b'x'; TEXT_LIMIT as usize + 1]).unwrap();
        let found = f.find("big.txt").unwrap();
        assert!(!found.previewable());
        assert!(read(&found).unwrap().is_none());
        std::fs::write(&big, vec![b'x'; TEXT_LIMIT as usize]).unwrap();
        let found = f.find("big.txt").unwrap();
        assert!(found.previewable());
        assert_eq!(read(&found).unwrap().unwrap().len() as u64, TEXT_LIMIT);
        let report = f.cwd.join("report.html");
        std::fs::write(&report, vec![b'a'; 5 * 1024 * 1024]).unwrap();
        let found = f.find("report.html").unwrap();
        assert!(found.previewable());
        assert_eq!(found.kind.mime, "text/plain; charset=utf-8");
    }

    #[test]
    fn admitted_handle_survives_replacement_without_reading_or_writing_symlink_target() {
        let f = Fixture::new();
        f.write(&f.cwd, "safe.txt", b"safe");
        f.write(&f.home, "outside.txt", b"secret");
        let found = locate_with(&f.cwd, Some(&f.home), "safe.txt", std::slice::from_ref(&f.cwd)).unwrap();
        std::fs::rename(f.cwd.join("safe.txt"), f.cwd.join("moved.txt")).unwrap();
        std::os::unix::fs::symlink(f.home.join("outside.txt"), f.cwd.join("safe.txt")).unwrap();
        assert_eq!(read(&found).unwrap().unwrap(), b"safe");
        assert!(write(&found, "changed", None, false).is_ok());
        assert_eq!(std::fs::read(f.home.join("outside.txt")).unwrap(), b"secret");
        assert!(locate_with(&f.cwd, Some(&f.home), "safe.txt", std::slice::from_ref(&f.cwd)).is_none());
    }

    #[test]
    fn every_file_kind_requires_a_root() {
        let f = Fixture::new();
        for name in ["x.txt", "x.png", "x.html", "x.rs"] {
            f.write(&f.cwd, name, b"data");
            assert!(locate_with(&f.cwd, Some(&f.home), name, &[]).is_none());
            assert!(locate_with(&f.cwd, Some(&f.home), name, std::slice::from_ref(&f.cwd)).is_some());
        }
    }

    #[test]
    fn kind_classification_rejects_unsupported_extensions() {
        assert_eq!(kind(Path::new("a.SVG")).unwrap().mime, "image/svg+xml");
        assert_eq!(kind(Path::new("a.pdf")).unwrap().name, "pdf");
        for other in [
            "a.exe",
            "a.env",
            "a.key",
            "a.pem",
            "a.png.exe",
            "png",
            ".png",
            "a.",
            "Makefile",
        ] {
            assert!(kind(Path::new(other)).is_none(), "{other}");
        }
    }
}
