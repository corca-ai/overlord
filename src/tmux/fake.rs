//! A model of the tmux server for unit tests: sessions, windows, and panes in rows of
//! columns. Tests drive production code through `tmux::run` and look at what became of
//! the windows. `viewport::tests::contract` runs the same steps against a real server,
//! so the model cannot drift from what tmux does.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

mod server;
mod window;

pub(crate) use server::Server;
pub(super) use server::client;
use server::real;
use window::{Row, Window};

/// What answers `tmux::run` on the current test thread. Without one every command fails:
/// a test must never reach the tmux server of the person running it.
pub(crate) enum Backend {
    None,
    Model(Box<Fake>),
    /// A real server on a socket of its own.
    Socket(String),
}

thread_local!(static BACKEND: RefCell<Backend> = const { RefCell::new(Backend::None) });

pub(crate) fn install(backend: Backend) {
    BACKEND.with(|b| *b.borrow_mut() = backend);
}

/// Looks into the model, or changes it behind the back of the code under test.
pub(crate) fn with<T>(f: impl FnOnce(&mut Fake) -> T) -> T {
    BACKEND.with(|b| match &mut *b.borrow_mut() {
        Backend::Model(fake) => f(fake),
        _ => unreachable!("no fake tmux installed"),
    })
}

pub(super) fn answer(args: &[&str]) -> Result<String, String> {
    BACKEND.with(|b| match &mut *b.borrow_mut() {
        Backend::None => Err("no tmux in this test".into()),
        Backend::Model(fake) => fake.run(args),
        Backend::Socket(name) => real(name, args),
    })
}

struct Session {
    id: u32,
    name: String,
    windows: BTreeMap<i64, u32>,
}

pub(crate) struct Fake {
    /// Every command that ran, its arguments joined by spaces.
    pub log: Vec<String>,
    /// The answer to `list-clients`.
    pub clients: String,
    /// Commands starting with this are refused.
    pub refuse: Option<&'static str>,
    /// Commands starting with this are never answered.
    pub silent: Option<&'static str>,
    /// Nothing is answered any more once a command starting with this has run.
    pub hang_after: Option<&'static str>,
    /// What to do before a command starting with this runs.
    pub before: Option<(&'static str, fn())>,
    /// `pane_mode` of every pane, such as `copy-mode`.
    pub mode: &'static str,
    /// Format variables of every pane that differ from an idle shell's.
    pub vars: HashMap<&'static str, &'static str>,
    /// The options of a pane by its number, as `show-options -p` lists them.
    pub options: HashMap<u32, String>,
    /// The process every pane reports: a live one, the test itself.
    pub pane_pid: u32,
    sessions: Vec<Session>,
    windows: BTreeMap<u32, Window>,
    layouts: HashMap<String, Vec<Row>>,
    next_session: u32,
    next_window: u32,
    next_pane: u32,
}

const VALUE_FLAGS: &str = "tscFxySE";

/// Flags with a value by their letter, the other flags together, and what follows them.
struct Args<'a> {
    values: HashMap<char, &'a str>,
    flags: String,
    rest: Vec<&'a str>,
}

impl<'a> Args<'a> {
    fn parse(args: &[&'a str]) -> Self {
        let (mut values, mut flags, mut rest) = (HashMap::new(), String::new(), Vec::new());
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            let letters = arg.strip_prefix('-').filter(|s| !s.is_empty());
            match letters {
                Some(l) if l.len() == 1 && VALUE_FLAGS.contains(l) => {
                    values.insert(l.chars().next().expect("one letter"), *it.next().expect("a value"));
                }
                Some(l) => flags.push_str(l),
                None => rest.push(*arg),
            }
        }
        Self { values, flags, rest }
    }

    fn get(&self, flag: char) -> Result<&'a str, String> {
        self.values.get(&flag).copied().ok_or(format!("-{flag} missing"))
    }

    fn has(&self, flag: char) -> bool {
        self.flags.contains(flag)
    }

    fn number(&self, flag: char) -> Option<u32> {
        self.values.get(&flag).and_then(|v| v.parse().ok())
    }
}

fn number(id: &str, sigil: char) -> Option<u32> {
    id.strip_prefix(sigil)?.parse().ok()
}

impl Fake {
    /// One session `work` holding one 120x40 window with the pane `%0`.
    pub(crate) fn new() -> Self {
        let mut fake = Self {
            log: Vec::new(),
            clients: String::new(),
            refuse: None,
            silent: None,
            hang_after: None,
            before: None,
            mode: "",
            vars: HashMap::new(),
            options: HashMap::new(),
            pane_pid: std::process::id(),
            sessions: Vec::new(),
            windows: BTreeMap::new(),
            layouts: HashMap::new(),
            next_session: 0,
            next_window: 0,
            next_pane: 0,
        };
        fake.new_session("work");
        fake
    }

    /// How often a command starting with `prefix` ran.
    pub(crate) fn ran(&self, prefix: &str) -> usize {
        self.log.iter().filter(|line| line.starts_with(prefix)).count()
    }

    fn new_session(&mut self, name: &str) -> u32 {
        let (window, pane) = self.new_window();
        self.sessions.push(Session {
            id: self.next_session,
            name: name.into(),
            windows: BTreeMap::from([(0, window)]),
        });
        self.next_session += 1;
        pane
    }

    fn new_window(&mut self) -> (u32, u32) {
        let (window, pane) = (self.next_window, self.next_pane);
        self.next_window += 1;
        self.next_pane += 1;
        self.windows.insert(window, Window::new(pane, "zsh", (120, 40)));
        (window, pane)
    }

    fn window_of(&self, target: &str) -> Result<u32, String> {
        let target = target.split_once(':').map_or(target, |(_, window)| window);
        let found = match (number(target, '%'), number(target, '@')) {
            (Some(pane), _) => self
                .windows
                .iter()
                .find(|(_, w)| w.order.contains(&pane))
                .map(|(id, _)| *id),
            (_, Some(window)) => Some(window).filter(|w| self.windows.contains_key(w)),
            _ => None,
        };
        found.ok_or(format!("can't find target: {target}"))
    }

    fn pane_and_window(&mut self, target: &str) -> Result<(u32, &mut Window), String> {
        let window = self.window_of(target)?;
        let window = self.windows.get_mut(&window).expect("a window");
        Ok((number(target, '%').unwrap_or(window.active), window))
    }

    fn session_mut(&mut self, target: &str) -> Result<&mut Session, String> {
        let id = target.split(':').next().and_then(|t| number(t, '$'));
        self.sessions
            .iter_mut()
            .find(|s| Some(s.id) == id)
            .ok_or(format!("can't find session: {target}"))
    }

    fn unlink(&mut self, window: u32) {
        self.sessions
            .iter_mut()
            .for_each(|s| s.windows.retain(|_, w| *w != window));
        self.sessions.retain(|s| !s.windows.is_empty());
    }

    fn remove_pane(&mut self, pane: u32) -> Result<(), String> {
        let id = self.window_of(&format!("%{pane}"))?;
        let window = self.windows.get_mut(&id).expect("a window");
        window.remove(pane);
        if window.order.is_empty() {
            self.windows.remove(&id);
            self.unlink(id);
        }
        Ok(())
    }

    fn run(&mut self, args: &[&str]) -> Result<String, String> {
        let line = args.join(" ");
        self.log.push(line.clone());
        if let Some((_, act)) = self.before.filter(|(prefix, _)| line.starts_with(prefix)) {
            act();
        }
        if self.refuse.is_some_and(|prefix| line.starts_with(prefix)) {
            return Err("refused".into());
        }
        if self.silent.is_some_and(|prefix| line.starts_with(prefix)) {
            return Err(super::NO_ANSWER.into());
        }
        if self.hang_after.is_some_and(|prefix| line.starts_with(prefix)) {
            self.silent = Some("");
        }
        let a = Args::parse(&args[1..]);
        match args[0] {
            "list-panes" | "list-windows" | "display-message" => self.show(args[0], &a),
            "list-clients" => Ok(self.clients.clone()),
            "show-options" if a.has('p') => self.pane_options(a.get('t')?),
            "show-options" => Ok(self.pane_and_window(a.get('t')?)?.1.policy.clone()),
            "set-option" => {
                self.pane_and_window(a.get('t')?)?.1.policy = a.rest.get(1).copied().unwrap_or_default().into();
                Ok(String::new())
            }
            "split-window" | "new-window" | "new-session" => self.create(args[0], &a),
            "swap-pane" | "join-pane" | "break-pane" | "move-window" | "kill-pane" => self.rearrange(args[0], &a),
            "resize-window" | "resize-pane" | "select-layout" => self.reshape(args[0], &a),
            _ => Ok(String::new()),
        }
    }

    fn pane_options(&self, pane: &str) -> Result<String, String> {
        let pane = number(pane, '%').ok_or("no pane")?;
        Ok(self.options.get(&pane).cloned().unwrap_or_default())
    }

    fn reshape(&mut self, command: &str, a: &Args) -> Result<String, String> {
        let id = self.window_of(a.get('t')?)?;
        let name = self.windows[&id].layout_name();
        self.layouts.insert(name, self.windows[&id].rows.clone());
        let window = self.windows.get_mut(&id).expect("a window");
        let pane = number(a.get('t')?, '%').unwrap_or(window.active);
        match command {
            "resize-window" => {
                window.resize(
                    a.number('x').unwrap_or(window.width),
                    a.number('y').unwrap_or(window.height),
                );
                window.policy = "manual".into();
            }
            "select-layout" => window.layout(a.rest.first().ok_or("no layout")?, &self.layouts)?,
            _ if a.has('Z') => {
                window.zoomed = !window.zoomed && window.order.len() > 1;
                window.active = pane;
            }
            _ => window.resize_pane(pane, a.number('x'), a.number('y')),
        }
        Ok(String::new())
    }

    fn create(&mut self, command: &str, a: &Args) -> Result<String, String> {
        let pane = match command {
            "new-session" => self.new_session(a.get('s')?),
            "new-window" => {
                let target = a.get('t')?;
                self.session_mut(target)?;
                let (window, pane) = self.new_window();
                self.link(window, target)?;
                pane
            }
            _ => {
                let pane = self.next_pane;
                let (beside, window) = self.pane_and_window(a.get('t')?)?;
                window.insert(pane, beside, false, a.has('v'));
                self.next_pane += 1;
                pane
            }
        };
        self.expand_for(a, pane)
    }

    /// Puts a window into `$session:index`, or the first free index of `$session:`.
    fn link(&mut self, window: u32, target: &str) -> Result<(), String> {
        let session = self.session_mut(target)?;
        let index = match target.split_once(':').map(|(_, index)| index).filter(|i| !i.is_empty()) {
            Some(index) => index.parse().map_err(|_| "bad index")?,
            None => (0..).find(|i| !session.windows.contains_key(i)).expect("a free index"),
        };
        if session.windows.contains_key(&index) {
            return Err(format!("index in use: {index}"));
        }
        session.windows.insert(index, window);
        Ok(())
    }

    fn rearrange(&mut self, command: &str, a: &Args) -> Result<String, String> {
        match command {
            "kill-pane" => self.remove_pane(number(a.get('t')?, '%').ok_or("no pane")?)?,
            "move-window" => {
                let (window, target) = (self.window_of(a.get('s')?)?, a.get('t')?);
                self.session_mut(target)?;
                self.link(window, target)?;
                let kept = (target.to_string(), window);
                self.unlink_elsewhere(&kept)?;
            }
            "swap-pane" => self.swap(a.get('s')?, a.get('t')?)?,
            "join-pane" => {
                let pane = number(a.get('s')?, '%').ok_or("no pane")?;
                self.window_of(a.get('t')?)?;
                self.remove_pane(pane)?;
                let (beside, window) = self.pane_and_window(a.get('t')?)?;
                window.insert(pane, beside, a.has('b'), a.has('v'));
            }
            _ => return self.break_pane(a),
        }
        Ok(String::new())
    }

    /// A moved window leaves the place it had: every index but the newest one.
    fn unlink_elsewhere(&mut self, (target, window): &(String, u32)) -> Result<(), String> {
        let id = self.session_mut(target)?.id;
        let wanted = target.split_once(':').and_then(|(_, i)| i.parse::<i64>().ok());
        for session in &mut self.sessions {
            let here: Vec<i64> = session
                .windows
                .iter()
                .filter(|(_, w)| *w == window)
                .map(|(i, _)| *i)
                .collect();
            let keep = (session.id == id).then(|| wanted.or(here.last().copied())).flatten();
            here.iter().filter(|i| Some(**i) != keep).for_each(|i| {
                session.windows.remove(i);
            });
        }
        self.sessions.retain(|s| !s.windows.is_empty());
        Ok(())
    }

    fn swap(&mut self, source: &str, target: &str) -> Result<(), String> {
        let (from, to) = (self.window_of(source)?, self.window_of(target)?);
        let (a, b) = (
            number(source, '%').ok_or("no pane")?,
            number(target, '%').ok_or("no pane")?,
        );
        for id in if from == to { vec![from] } else { vec![from, to] } {
            let window = self.windows.get_mut(&id).expect("a window");
            window.swap(a, b);
            // Across windows the selection stays with the place, within one with the pane.
            if from != to && [a, b].contains(&window.active) {
                window.active = if window.active == a { b } else { a };
            }
        }
        Ok(())
    }

    fn break_pane(&mut self, a: &Args) -> Result<String, String> {
        let source = a.get('s').or_else(|_| a.get('t'))?;
        let (pane, old) = (number(source, '%').ok_or("no pane")?, self.window_of(source)?);
        if self.windows[&old].order.len() == 1 {
            return Err("can't break with only one pane".into());
        }
        let size = (self.windows[&old].width, self.windows[&old].height);
        // Without a target it is the session used last, whichever the pane is in.
        let last = self.sessions.last().map(|s| format!("${}:", s.id));
        let target = a.get('t').map(String::from).ok().or(last).ok_or("no session")?;
        self.remove_pane(pane)?;
        let id = self.next_window;
        self.next_window += 1;
        self.windows.insert(id, Window::new(pane, "zsh", size));
        self.link(id, &target)?;
        self.expand_for(a, pane)
    }

    fn expand_for(&self, a: &Args, pane: u32) -> Result<String, String> {
        if !a.has('P') {
            return Ok(String::new());
        }
        let row = self.rows_of(|p| p == pane).pop().ok_or("no pane")?;
        Ok(expand(a.get('F')?, &row) + "\n")
    }

    fn show(&self, command: &str, a: &Args) -> Result<String, String> {
        let rows = match (command, a.values.get(&'t')) {
            ("list-windows", Some(session)) => {
                let mut rows = self.rows_of(|_| true);
                rows.retain(|r| r["session_id"] == *session);
                rows.dedup_by_key(|r| r["window_id"].clone());
                rows
            }
            ("list-panes", Some(target)) => {
                let window = &self.windows[&self.window_of(target)?];
                self.rows_of(|p| window.order.contains(&p))
            }
            (_, Some(target)) => {
                let active = self.windows[&self.window_of(target)?].active;
                self.rows_of(|p| p == number(target, '%').unwrap_or(active))
            }
            _ => self.rows_of(|_| true),
        };
        let format = a.values.get(&'F').or(a.rest.first()).ok_or("no format")?;
        Ok(rows.iter().map(|r| expand(format, r) + "\n").collect())
    }

    /// The format variables of the panes `wanted`, in the order tmux lists them.
    fn rows_of(&self, wanted: impl Fn(u32) -> bool) -> Vec<HashMap<&'static str, String>> {
        let mut out = Vec::new();
        for session in &self.sessions {
            for (index, id) in &session.windows {
                for (at, pane) in self.windows[id].order.iter().enumerate().filter(|(_, p)| wanted(**p)) {
                    let mut row = self.variables(*id, *pane);
                    row.insert("session_id", format!("${}", session.id));
                    row.insert("session_name", session.name.clone());
                    row.insert("window_index", index.to_string());
                    row.insert("pane_index", at.to_string());
                    out.push(row);
                }
            }
        }
        out
    }

    fn variables(&self, id: u32, pane: u32) -> HashMap<&'static str, String> {
        let window = &self.windows[&id];
        let (left, top, width, height) = window.place(pane);
        let mut out: HashMap<_, String> = HashMap::from([
            ("pid", "4200".into()),
            ("pane_id", format!("%{pane}")),
            ("pane_pid", self.pane_pid.to_string()),
            ("pane_current_path", std::env::temp_dir().to_string_lossy().into_owned()),
            ("pane_left", left.to_string()),
            ("pane_top", top.to_string()),
            ("pane_width", width.to_string()),
            ("pane_height", height.to_string()),
            ("pane_active", u8::from(window.active == pane).to_string()),
            ("pane_mode", self.mode.into()),
            ("pane_title", format!("title {pane}")),
            ("window_id", format!("@{id}")),
            ("window_name", window.name.clone()),
            ("window_width", window.width.to_string()),
            ("window_height", window.height.to_string()),
            ("window_layout", window.layout_name()),
            ("window_zoomed_flag", u8::from(window.zoomed).to_string()),
            ("cursor_x", "0".into()),
            ("cursor_y", "0".into()),
            ("cursor_flag", "1".into()),
            ("alternate_on", "0".into()),
            ("labelled", u8::from(self.options.contains_key(&pane)).to_string()),
        ]);
        out.extend(self.vars.iter().map(|(name, value)| (*name, value.to_string())));
        out
    }
}

fn expand(format: &str, row: &HashMap<&'static str, String>) -> String {
    let mut out = String::new();
    let format = format.replace(super::LABELLED, "#{labelled}");
    let mut rest = format.as_str();
    while let Some((before, after)) = rest.split_once("#{") {
        let (name, tail) = after.split_once('}').expect("a closed variable");
        out.push_str(before);
        out.push_str(row.get(name).map_or("", String::as_str));
        rest = tail;
    }
    out + rest
}
