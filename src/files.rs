//! Read-only preview of the image, document and source files an agent names on
//! its terminal. Nothing here runs unless the dashboard asks about one path: a stat to
//! learn whether it exists, and one bounded read when it is opened. No watching,
//! no index, nothing kept.
use crate::file_replace::Replacement;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Images and PDFs are shown as they are; HTML is served as text (rendered in a
/// sandboxed iframe) up to `HTML_LIMIT`; other documents/source up to `TEXT_LIMIT`.
const BINARY_LIMIT: u64 = 16 * 1024 * 1024;
const HTML_LIMIT: u64 = 32 * 1024 * 1024;
const TEXT_LIMIT: u64 = 2 * 1024 * 1024;

/// `guarded`: source and configuration files. Outside the agent's own directory
/// they are served only from paths without a hidden component, which keeps
/// credentials (`~/.ssh`, `~/.codex/auth.json`, `~/.config/…`) out of reach,
/// or from under a directory listed in `OVERLORD_FILE_ROOTS`.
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
}
impl Found {
    pub fn previewable(&self) -> bool {
        self.size <= self.kind.limit
    }
}

/// `OVERLORD_FILE_ROOTS`: absolute directories, separated like `PATH`, under which
/// guarded files are served although the path has a hidden component. None by default.
fn extra_roots() -> Vec<PathBuf> {
    std::env::var_os("OVERLORD_FILE_ROOTS")
        .map(|list| std::env::split_paths(&list).collect())
        .unwrap_or_default()
}

/// Whether `path`, already canonical, lies under one of `roots`. A root is compared in
/// its canonical form, so a link inside a root that leads out of it admits nothing.
fn under_root(path: &Path, roots: &[PathBuf]) -> bool {
    roots
        .iter()
        .filter(|root| root.is_absolute())
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .any(|root| path.starts_with(root))
}

/// The existing regular file that `name` refers to when written in a terminal
/// whose working directory is `cwd`: absolute, `~/…`, or relative to `cwd`.
pub fn locate(cwd: &Path, home: Option<&Path>, name: &str) -> Option<Found> {
    locate_with(cwd, home, name, &extra_roots())
}

/// The existing regular file at the absolute path `name`, for an address that names
/// no terminal. There is no working directory to resolve a relative name or `~/`
/// against, and none whose hidden directories are the agent's own: a guarded file on a
/// hidden path is served only under a directory listed in `OVERLORD_FILE_ROOTS`.
pub fn locate_absolute(name: &str) -> Option<Found> {
    locate_absolute_with(name, &extra_roots())
}

fn locate_absolute_with(name: &str, roots: &[PathBuf]) -> Option<Found> {
    let path = Path::new(name);
    if !nameable(name) || !path.is_absolute() {
        return None;
    }
    admit(path.to_path_buf(), kind(path)?, None, roots)
}

fn nameable(name: &str) -> bool {
    !name.is_empty() && name.len() <= 4096 && !name.contains('\0')
}

fn locate_with(cwd: &Path, home: Option<&Path>, name: &str, roots: &[PathBuf]) -> Option<Found> {
    if !nameable(name) {
        return None;
    }
    let asked = kind(Path::new(name))?;
    let path = match name.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None => cwd.join(name), // an absolute name replaces `cwd`
    };
    admit(path, asked, std::fs::canonicalize(cwd).ok().as_deref(), roots)
}

/// Whether nothing on the way to `path`, already canonical, is hidden, but in the agent's own
/// `project` or under one of `roots`.
fn in_the_open(path: &Path, project: Option<&Path>, roots: &[PathBuf]) -> bool {
    let hidden = path.components().any(|part| {
        part.as_os_str()
            .to_str()
            .is_none_or(|name| name.starts_with('.') && name != "." && name != "..")
    });
    !hidden || project.is_some_and(|project| path.starts_with(project)) || under_root(path, roots)
}

/// Whether what the folder `path`, already canonical, holds may be told to a page that looks
/// around from `project`: under the rule that source files are served by.
pub fn may_list(path: &Path, project: &Path) -> bool {
    in_the_open(path, Some(project), &extra_roots())
}

/// The file at `path` if it is of the kind `asked` for and may be served: `project` is
/// the directory whose hidden paths are the agent's own, when there is one.
fn admit(path: PathBuf, asked: Kind, project: Option<&Path>, roots: &[PathBuf]) -> Option<Found> {
    // A link named like a picture must not hand out another kind of file.
    let path = std::fs::canonicalize(path).ok()?;
    let actual = kind(&path).filter(|k| k.name == asked.name)?;
    if actual.guarded && !in_the_open(&path, project, roots) {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    meta.is_file().then_some(Found {
        kind: actual,
        size: meta.len(),
        path,
    })
}

/// The file's bytes, or `None` when it is (or has grown) too large to preview.
pub fn read(found: &Found) -> std::io::Result<Option<Vec<u8>>> {
    // Leave room for the EOF probe so exact powers of two don't double the allocation.
    let file = File::open(&found.path)?;
    let mut bytes = Vec::with_capacity((found.size.min(found.kind.limit) + 1) as usize);
    file.take(found.kind.limit + 1).read_to_end(&mut bytes)?;
    Ok((bytes.len() as u64 <= found.kind.limit).then_some(bytes))
}

pub fn etag(bytes: &[u8]) -> String {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    // Interleave the independent forward and reverse hash chains.
    for (&front, &back) in bytes.iter().zip(bytes.iter().rev()) {
        h1 ^= u64::from(front);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(back);
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
    }
    format!("\"{h1:016x}{h2:016x}-{}\"", bytes.len())
}

#[derive(Debug)]
pub enum WriteError {
    Conflict(String),
    TooLarge,
    Invalid(String),
}

impl From<std::io::Error> for WriteError {
    fn from(e: std::io::Error) -> Self {
        Self::Invalid(e.to_string())
    }
}

fn check_unchanged(found: &Found, expected: Option<&str>) -> Result<(), WriteError> {
    let Some(expected) = expected else { return Ok(()) };
    let current = etag(&read(found)?.ok_or(WriteError::TooLarge)?);
    if current != expected {
        return Err(WriteError::Conflict(current));
    }
    Ok(())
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
    let expected = expected_etag.filter(|_| !force);
    let saved = (bytes.len() as u64, etag(bytes));
    match check_unchanged(found, expected) {
        // Saved before, by a request whose answer was lost on the way.
        Err(WriteError::Conflict(current)) if current == saved.1 => return Ok(saved),
        checked => checked?,
    }
    match Replacement::prepare(&found.path, bytes)? {
        Some(replacement) => {
            // Writing the copy took a while, in which an agent may have saved the file.
            check_unchanged(found, expected)?;
            replacement.commit()?;
        }
        None => std::fs::write(&found.path, bytes)?,
    }
    Ok(saved)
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
            locate(&self.cwd, Some(&self.home), name)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn only_existing_images_and_documents_are_found_wherever_the_terminal_names_them() {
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
        assert!(find(&at(&f.cwd, "src/main.rs"), &[]).is_some());
        assert!(find(&at(&f.home, ".cache/app/shot.png"), &[]).is_some());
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
    fn a_listed_root_is_canonical_and_a_relative_or_missing_one_admits_nothing() {
        let (f, _) = rooted();
        std::os::unix::fs::symlink(f.home.join(".cache/app"), f.home.join("linked-root")).unwrap();
        let find = |roots: &[PathBuf]| locate_with(&f.cwd, Some(&f.home), "~/.cache/app/run.log", roots);
        assert!(find(&[f.home.join("linked-root")]).is_some());
        for useless in [PathBuf::from(".cache/app"), PathBuf::new(), f.home.join(".cache/none")] {
            assert!(find(std::slice::from_ref(&useless)).is_none(), "{useless:?}");
        }
    }

    #[test]
    fn guarded_source_files_allow_project_hidden_dirs_and_block_external_hidden_paths() {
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
        for refused in ["~/.ssh/config.json", "~/.codex/auth.json", "~/other/.cache/x.toml"] {
            assert!(f.find(refused).is_none(), "{refused}");
        }
        assert!(f.find(f.home.join(".codex/auth.json").to_str().unwrap()).is_none());
    }

    #[test]
    fn guarded_symlinks_and_unguarded_images_in_hidden_dirs() {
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
    fn symlinks_follow_matching_kinds_and_reject_mismatched_or_unserved_targets() {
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
        assert_eq!(f.find("alias.txt").unwrap().path, f.cwd.join("docs/plan.md"));
    }

    #[test]
    fn etags_stay_compatible_with_open_editors() {
        assert_eq!(etag(b""), r#""cbf29ce48422232584222325cbf29ce4-0""#);
        assert_eq!(etag(b"abc"), r#""e71fa2190541574b8d0bd4f74b1d724c-3""#);
        assert_eq!(
            etag(&(0..=255).collect::<Vec<u8>>()),
            r#""4242dc5249c33625ab8c2da1da9ac4e4-256""#
        );
    }

    #[test]
    fn a_save_replaces_the_file_unless_it_changed_meanwhile() {
        let f = Fixture::new();
        f.write(&f.cwd, "docs/plan.md", b"old");
        let found = f.find("docs/plan.md").unwrap();
        let (size, saved) = write(&found, "new", Some(&etag(b"old")), false).unwrap();
        assert_eq!((size, saved.clone()), (3, etag(b"new")));
        let late = write(&found, "late", Some(&etag(b"old")), false);
        assert!(matches!(late, Err(WriteError::Conflict(now)) if now == etag(b"new")));
        assert_eq!(std::fs::read(&found.path).unwrap(), b"new");
        assert_eq!(
            write(&found, "new", Some(&etag(b"old")), false).unwrap(),
            (3, saved.clone()),
            "asked again"
        );
        write(&found, "forced", Some(&etag(b"old")), true).unwrap();
        assert_eq!(std::fs::read(&found.path).unwrap(), b"forced");
        assert_eq!(std::fs::read_dir(f.cwd.join("docs")).unwrap().count(), 1);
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
