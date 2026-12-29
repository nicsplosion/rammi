//! The pages that edit files other than the theme: the settings the widgets share
//! (rammi.toml), and one page per widget: its theme, frame and pane look in its own file,
//! its own settings rows from the widget itself (`served`), and running it: start, stop,
//! restart, move with draga, open beside the editor in a pane.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rammi::list::{Kind, Row};
use rammi::shell::serve::{ServedKind, ServedRow};

use crate::files::Doc;
use crate::keys::{self, Key};
use crate::served::{self, Served};
use crate::units::{self, Ask, Found, Instance, Launch, Mux, Procs, Systemctl};

/// How often the widgets' state is read again.
const REFRESH: Duration = Duration::from_secs(3);
/// After starting, stopping or restarting one: soon, to show the outcome.
const SOON: Duration = Duration::from_millis(800);
/// How long a note (e.g. "restarting") replaces a widget's state.
const NOTE: Duration = Duration::from_secs(4);
/// How long a newly added panel may take to open before it is no longer asked to be placed.
const PLACE_WAIT: Duration = Duration::from_secs(12);

/// A widget's single colors, which its file may set over its theme.
const COLOR_KEYS: &[&str] = &["border", "text", "accent", "alarm", "gradient"];
/// A served row that only the running widget can use.
const IN_WIDGET: &str = "in the panel";

/// Where the files are.
pub struct Paths {
    /// rammi.toml (`rammi::config::shared_path`).
    pub shared: PathBuf,
    /// `~/.config`, where each widget's own folder is.
    pub config_home: PathBuf,
    /// Runs this instead of each widget's own binary (tests).
    pub program: Option<PathBuf>,
}

/// The outside world, each part behind a trait so tests touch none of it.
pub struct World {
    pub sc: Box<dyn Systemctl>,
    pub procs: Procs,
    pub launch: Box<dyn Launch>,
    /// The multiplexer the editor runs in, if any.
    pub mux: Option<Mux>,
}

/// The shown widget's own settings rows, from the widget (`served`).
struct Own {
    widget: usize,
    served: Result<Served, String>,
    /// The file's mtime after the last answer: changed elsewhere, the rows are fetched again.
    seen: Option<SystemTime>,
}

/// One widget.
struct Entry {
    found: Found,
    /// Its instances: those with a config file, a running copy or a unit.
    ids: Vec<u32>,
    /// The instance the page shows and edits; `None` while there is none.
    id: Option<u32>,
    /// Every running copy that is an instance.
    all: Vec<Instance>,
    /// The shown instance's running copies.
    running: Vec<Instance>,
    /// Remove was pressed once: the next press removes.
    confirm: bool,
    /// Its file, as last read.
    doc: Result<Doc, String>,
    /// What the last button did, shown for a moment.
    note: Option<(String, Instant)>,
}

impl Entry {
    /// The shown instance's unit: only the first instance has one.
    fn unit(&self) -> Option<&units::UnitState> {
        self.found.unit.as_ref().filter(|_| self.id == Some(1))
    }

    fn unit_running(&self) -> bool {
        self.unit().is_some_and(|u| u.running())
    }

    fn running(&self) -> bool {
        !self.running.is_empty() || self.unit_running()
    }

    fn panels(&self) -> Vec<Instance> {
        self.running.iter().copied().filter(|i| i.panel).collect()
    }

    fn removable(&self) -> bool {
        self.id.is_some_and(|d| d > 1 && d < ELSEWHERE) && !self.running()
    }

    /// Its file, if it could be read.
    fn file(&self) -> Option<&Doc> {
        self.doc.as_ref().ok()
    }

    /// Its panel's look is its own: `[panel] look = "own"`, or it sets a look key itself.
    fn own_look(&self) -> bool {
        self.file().is_some_and(|d| {
            d.get(Some(keys::LOOK_TABLE), keys::LOOK_KEY)
                .and_then(|v| v.as_str())
                == Some(keys::OWN_LOOK)
                || keys::PANE.iter().any(|k| k.is_set(d))
        })
    }

    /// Takes `key` from rammi.toml: its file is readable and leaves the key out.
    fn follows(&self, key: Key) -> bool {
        self.file().is_some_and(|d| !key.is_set(d))
    }

    fn state(&self, now: Instant) -> String {
        if let Some((n, until)) = &self.note
            && now < *until
        {
            return n.clone();
        }
        if !self.running.is_empty() {
            let place = if self.running.iter().any(|i| i.panel) {
                ""
            } else {
                " in a pane"
            };
            return format!("running{place}");
        }
        match self.unit().map(|u| u.active.as_str()) {
            None | Some("inactive") => "stopped".into(),
            Some("active") => "running".into(),
            Some("activating") => "starting".into(),
            Some("deactivating") => "stopping".into(),
            Some(other) => other.into(),
        }
    }
}

/// What a page edits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Shared,
    Widget(usize),
}

/// A row of a page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    /// `keys::shared()[n]`.
    Shared(usize),
    SharedBad,
    PaneHeading,
    /// The shared `keys::PANE[n]`.
    Pane(usize),
    /// Writes the drafts over their files.
    Save,
    /// Drops the drafts: the running widgets go back to their files.
    Discard,
    /// What the user calls the shown instance (`[names]` in rammi.toml).
    Name,
    /// Which of the widget's instances the page shows.
    Instance,
    Add,
    Remove,
    State,
    /// Lights the running instance's frame up, to show which one the page edits.
    Mark,
    /// `keys::OWN[n]` in the widget's file.
    Own(usize),
    OwnColors,
    /// The widget's pane: shared or own.
    Look,
    /// The widget's own `keys::PANE[n]`.
    OwnPane(usize),
    OwnBad,
    /// Row `n` of the widget's own settings, as the widget serves it.
    Served(usize),
    /// Why the widget's own rows can't be shown.
    ServedNote,
    RunHeading,
    /// Start or stop it.
    Run,
    /// Move its panel with draga.
    Place,
    /// Open it in a pane beside the editor.
    Beside,
}

/// `path` as a person writes it: `~` for the home folder.
fn short(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.and_then(|h| path.strip_prefix(h).ok().map(Path::to_path_buf)) {
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// One instance of a widget, for a list of them all.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub widget: usize,
    pub id: u32,
    pub name: String,
    pub running: bool,
}

/// The files as last read, and the widgets.
/// The first number of the instances on a file of their own choosing (`Board::elsewhere`).
const ELSEWHERE: u32 = 1_000_000;

/// Instance `id` of `widget`'s config file: a numbered one's, or the file a hand-started
/// copy was given.
fn file_of(home: &Path, elsewhere: &[(String, PathBuf)], widget: &str, id: u32) -> PathBuf {
    match elsewhere.get(id.wrapping_sub(ELSEWHERE) as usize) {
        Some((_, file)) if id >= ELSEWHERE => file.clone(),
        _ => units::instance_file(home, widget, id),
    }
}

/// An instance taken off the list and closed: Save removes its file, Discard brings it back.
struct Removed {
    widget: String,
    id: u32,
    /// It ran, so Discard starts it again.
    ran: bool,
}

pub struct Board {
    paths: Paths,
    /// Config files of running copies that are no numbered instance's (started by hand
    /// with `--config`), by widget: each is instance `ELSEWHERE` + its place here.
    elsewhere: Vec<(String, PathBuf)>,
    world: World,
    /// The files with a draft: changes the running widgets already show, not saved yet.
    drafts: Vec<PathBuf>,
    /// How many of those differ from their files, as of the last `refresh`.
    unsaved: usize,
    removed: Vec<Removed>,
    shared: Result<Doc, String>,
    themes: Vec<String>,
    /// The themes' colors, for showing a page's widget in its own.
    theme_colors: Vec<rammi::colors::Theme>,
    widgets: Vec<Entry>,
    own: Option<Own>,
    next_refresh: Instant,
    /// The shared look changed: the editor's own panel takes it too.
    pub look_changed: bool,
    /// A panel just added (widget, instance), to be placed once it has opened, until when.
    placing: Option<(usize, u32, Instant)>,
}

impl Board {
    pub fn new(paths: Paths, world: World) -> Board {
        let mut s = Board {
            paths,
            elsewhere: Vec::new(),
            world,
            drafts: Vec::new(),
            unsaved: 0,
            removed: Vec::new(),
            shared: Err(String::new()),
            themes: Vec::new(),
            theme_colors: Vec::new(),
            widgets: Vec::new(),
            own: None,
            next_refresh: Instant::now(),
            look_changed: false,
            placing: None,
        };
        s.adopt_drafts();
        s.refresh();
        s
    }

    /// Drafts left by an editor that ended without saving or discarding: its unsaved
    /// changes are this one's.
    fn adopt_drafts(&mut self) {
        let Ok(dir) = std::fs::read_dir(rammi::config::draft_dir()) else {
            return;
        };
        for e in dir.flatten() {
            let real = PathBuf::from(e.file_name().to_string_lossy().replace('%', "/"));
            let ours = real == self.paths.shared || real.starts_with(&self.paths.config_home);
            if ours && !self.drafts.contains(&real) {
                self.drafts.push(real);
            }
        }
    }

    /// The draft of `real` to write a change to, made from the file at the first change.
    fn draft(&mut self, real: &Path) -> Result<PathBuf, String> {
        let draft = rammi::config::draft_path(real);
        if !draft.is_file() {
            let text = match std::fs::read_to_string(real) {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(format!("{}: {e}", real.display())),
            };
            rammi::config::write_atomic(&draft, &text).map_err(|e| e.to_string())?;
        }
        if !self.drafts.iter().any(|d| d == real) {
            self.drafts.push(real.to_path_buf());
        }
        Ok(draft)
    }

    /// How many changes aren't saved yet: files that differ, and instances removed.
    pub fn unsaved(&self) -> usize {
        self.unsaved + self.removed.len()
    }

    fn count_unsaved(&mut self) {
        self.drafts
            .retain(|real| rammi::config::draft_path(real).is_file());
        self.unsaved = (self.drafts.iter())
            .filter(|real| {
                let draft = std::fs::read_to_string(rammi::config::draft_path(real)).ok();
                draft != std::fs::read_to_string(real).ok()
            })
            .count();
    }

    /// Writes every draft over its file, and removes the files of the instances taken off
    /// the list (the first one's unit no longer starts at login). The running panels
    /// already show all of it.
    pub fn save_all(&mut self) -> Result<(), String> {
        for r in std::mem::take(&mut self.removed) {
            // Its name goes with it, through the draft the loop below writes.
            let key = Self::name_key(&r.widget, r.id);
            let named = (self.shared.as_ref().ok())
                .is_some_and(|d| d.get(Some(Self::NAMES), &key).is_some());
            if named {
                let shared = self.paths.shared.clone();
                let _ = self.draft(&shared).and_then(|path| {
                    let mut doc = Doc::load(&path)?;
                    doc.remove(Some(Self::NAMES), &key);
                    doc.save().map_err(|e| e.to_string())
                });
            }
            let file = units::instance_file(&self.paths.config_home, &r.widget, r.id);
            self.drafts.retain(|d| *d != file);
            let _ = std::fs::remove_file(rammi::config::draft_path(&file));
            if let Err(e) = std::fs::remove_file(&file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                self.refresh();
                return Err(format!("{}: {e}", file.display()));
            }
            let unit =
                (self.widgets.iter()).any(|e| e.found.name == r.widget && e.found.unit.is_some());
            if r.id == 1 && unit {
                let _ = self.world.sc.act("disable", &units::unit(&r.widget));
            }
        }
        for real in std::mem::take(&mut self.drafts) {
            let draft = rammi::config::draft_path(&real);
            let done = std::fs::read_to_string(&draft)
                .and_then(|text| rammi::config::write_atomic(&real, &text))
                .and_then(|()| std::fs::remove_file(&draft));
            if let Err(e) = done {
                self.drafts.push(real.clone());
                self.refresh();
                return Err(format!("{}: {e}", real.display()));
            }
        }
        self.refresh();
        Ok(())
    }

    /// Drops every draft. The running widgets read their files again; one added and never
    /// saved is closed.
    pub fn discard_all(&mut self) {
        let dropped = std::mem::take(&mut self.drafts);
        for real in &dropped {
            let _ = std::fs::remove_file(rammi::config::draft_path(real));
        }
        let shared = dropped.contains(&self.paths.shared);
        for i in 0..self.widgets.len() {
            let home = &self.paths.config_home;
            let name = &self.widgets[i].found.name;
            let (mut close, mut reread) = (Vec::new(), Vec::new());
            for copy in &self.widgets[i].all {
                let file = file_of(home, &self.elsewhere, name, copy.id.unwrap_or(1));
                if dropped.contains(&file) && !file.exists() {
                    close.push(*copy);
                } else if shared || dropped.contains(&file) {
                    reread.push(*copy);
                }
            }
            if !close.is_empty() {
                let _ = self.world.procs.ask(&close, Ask::Close);
            }
            if !reread.is_empty() {
                let _ = self.world.procs.ask(&reread, Ask::Reread);
            }
        }
        self.look_changed |= shared;
        for r in std::mem::take(&mut self.removed) {
            let at = self.widgets.iter().position(|e| e.found.name == r.widget);
            if let Some(i) = at.filter(|_| r.ran) {
                self.show(i, Some(r.id));
                self.start(i);
            }
        }
        self.next_refresh = Instant::now() + SOON;
        self.refresh();
    }

    /// Takes instance `id` of widget `i` off the list and closes it. Its file stays until
    /// Save; one that was only ever a draft, or runs on a file of the user's own choosing,
    /// has nothing to bring back.
    pub fn remove_listed(&mut self, i: usize, id: u32) {
        let Some(e) = self.widgets.get(i) else { return };
        let name = e.found.name.clone();
        let copies: Vec<Instance> = (e.all.iter().copied())
            .filter(|c| c.id == Some(id))
            .collect();
        let unit = id == 1 && e.found.unit.is_some();
        let by_unit = unit && e.found.unit.as_ref().is_some_and(|u| u.running());
        if by_unit {
            let _ = self.world.sc.act("stop", &units::unit(&name));
        } else if !copies.is_empty() {
            let _ = self.world.procs.ask(&copies, Ask::Close);
        }
        if id < ELSEWHERE {
            let file = units::instance_file(&self.paths.config_home, &name, id);
            if file.exists() || unit {
                self.removed.push(Removed {
                    widget: name,
                    id,
                    ran: by_unit || !copies.is_empty(),
                });
            } else {
                self.drafts.retain(|d| *d != file);
                let _ = std::fs::remove_file(rammi::config::draft_path(&file));
            }
        }
        self.next_refresh = Instant::now() + SOON;
        self.refresh();
    }

    /// Every instance there is, of every widget: with a file, a draft, a unit or running.
    pub fn instances(&self) -> Vec<Listed> {
        let mut v = Vec::new();
        for (widget, e) in self.widgets.iter().enumerate() {
            let name = &e.found.name;
            for &id in &e.ids {
                if self.removed.iter().any(|r| r.widget == *name && r.id == id) {
                    continue;
                }
                let label = match self.elsewhere.get(id.wrapping_sub(ELSEWHERE) as usize) {
                    Some((_, file)) if id >= ELSEWHERE => {
                        format!("{} · {}", rammi::names::purpose(name), short(file))
                    }
                    _ => self.shown(widget, id),
                };
                let unit = id == 1 && e.found.unit.as_ref().is_some_and(|u| u.running());
                let running = unit || e.all.iter().any(|c| c.id == Some(id));
                // A unit that neither runs nor starts at login, with no file: not one of
                // the user's panels.
                let file = units::instance_file(&self.paths.config_home, name, id);
                let kept = id >= ELSEWHERE
                    || running
                    || rammi::config::current(&file).exists()
                    || e.found.unit.as_ref().is_some_and(|u| u.enabled());
                if !kept {
                    continue;
                }
                v.push(Listed {
                    widget,
                    id,
                    name: label,
                    running,
                });
            }
        }
        v
    }

    /// Shows widget `i`'s instance `id` on its page.
    pub fn open(&mut self, i: usize, id: u32) {
        if i < self.widgets.len() {
            self.show(i, Some(id));
            self.enter(Some(Page::Widget(i)));
            self.mark(i);
        }
    }

    /// Lights up the frame of widget `i`'s shown instance for a moment, wherever it runs:
    /// which of several the page is about.
    fn mark(&mut self, i: usize) {
        let copies = self.widgets[i].running.clone();
        if !copies.is_empty() {
            let _ = self.world.procs.ask(&copies, Ask::Mark);
        }
    }

    /// The widgets' programs, in page order (`omr`, `systm-cpu`).
    pub fn names(&self) -> Vec<&str> {
        self.widgets.iter().map(|e| e.found.name.as_str()).collect()
    }

    /// What each is called on screen, in page order (`music`, `cpu`).
    pub fn shown_names(&self) -> Vec<&str> {
        (self.widgets.iter())
            .map(|e| rammi::names::purpose(&e.found.name))
            .collect()
    }

    pub fn shared_path(&self) -> &Path {
        &self.paths.shared
    }

    /// Reads the files, the units and the running widgets again.
    pub fn refresh(&mut self) {
        self.shared = Doc::load(&rammi::config::current(&self.paths.shared));
        let mut themes = self
            .shared
            .as_ref()
            .ok()
            .and_then(|d| rammi::colors::parse_themes(&d.doc.to_string()).ok())
            .unwrap_or_default();
        if themes.is_empty() {
            themes =
                rammi::colors::parse_themes(rammi::colors::BUILT_IN_THEMES).unwrap_or_default();
        }
        self.themes = themes.iter().map(|t| t.name.clone()).collect();
        self.theme_colors = themes;
        let found = units::all(self.world.sc.as_ref(), crate::config::APP);
        let scan = self.world.procs.scan();
        let mut old = std::mem::take(&mut self.widgets);
        let mut elsewhere = std::mem::take(&mut self.elsewhere);
        self.widgets = found
            .into_iter()
            .map(|f| {
                let home = &self.paths.config_home;
                let mut other = |file: &Path| {
                    let at = elsewhere
                        .iter()
                        .position(|(w, p)| *w == f.name && p == file)
                        .unwrap_or_else(|| {
                            elsewhere.push((f.name.clone(), file.to_path_buf()));
                            elsewhere.len() - 1
                        });
                    Some(ELSEWHERE + at as u32)
                };
                let all: Vec<Instance> = units::pick(&scan, &f.name, home, &mut other);
                let mut ids = units::instance_ids(home, &f.name);
                ids.extend(all.iter().filter_map(|i| i.id));
                ids.extend(f.unit.is_some().then_some(1));
                // One added and not saved yet has only its draft.
                ids.extend(
                    (self.drafts.iter()).filter_map(|d| units::instance_of(home, &f.name, d)),
                );
                ids.sort_unstable();
                ids.dedup();
                let old = old
                    .iter()
                    .position(|o| o.found.name == f.name)
                    .map(|i| old.swap_remove(i));
                let id = old
                    .as_ref()
                    .and_then(|o| o.id)
                    .filter(|d| ids.contains(d))
                    .or(ids.first().copied());
                let mut e = Entry {
                    running: all.iter().copied().filter(|i| i.id == id).collect(),
                    doc: Doc::load(&rammi::config::current(&file_of(
                        home,
                        &elsewhere,
                        &f.name,
                        id.unwrap_or(1),
                    ))),
                    found: f,
                    ids,
                    id,
                    all,
                    confirm: false,
                    note: None,
                };
                if let Some(o) = old.filter(|o| o.id == e.id) {
                    e.note = o.note;
                    e.confirm = o.confirm;
                }
                e
            })
            .collect();
        self.elsewhere = elsewhere;
        // Own rows whose file changed elsewhere are fetched again.
        if let Some(own) = &self.own
            && own.seen != self.mtime(own.widget)
        {
            let i = own.widget;
            let again = self.serve(i);
            self.set_own(Some(again));
        }
        self.count_unsaved();
        self.next_refresh = Instant::now() + REFRESH;
        self.place_added();
    }

    /// The page shown changed: a widget's page has its own rows served, ended on leaving.
    pub fn enter(&mut self, page: Option<Page>) {
        match page {
            Some(Page::Widget(i)) if i < self.widgets.len() => {
                if self.own.as_ref().is_none_or(|o| o.widget != i) {
                    self.set_own(None);
                    let own = self.serve(i);
                    self.set_own(Some(own));
                }
            }
            _ => self.set_own(None),
        }
    }

    fn config_path(&self, i: usize) -> PathBuf {
        let e = &self.widgets[i];
        file_of(
            &self.paths.config_home,
            &self.elsewhere,
            &e.found.name,
            e.id.unwrap_or(1),
        )
    }

    /// Widget `i`'s binary and arguments to run the shown instance: past the first, on its
    /// own file.
    fn run_args(&self, i: usize) -> Result<(PathBuf, Vec<String>), String> {
        let (p, mut args) = self.binary(i)?;
        if self.widgets[i].id.is_some_and(|d| d > 1) {
            args.extend(["--config".into(), self.config_path(i).display().to_string()]);
        }
        Ok((p, args))
    }

    /// Shows another of widget `i`'s instances.
    fn show(&mut self, i: usize, id: Option<u32>) {
        let e = &mut self.widgets[i];
        e.id = id;
        e.note = None;
        e.confirm = false;
        self.refresh();
        if self.own.as_ref().is_some_and(|o| o.widget == i) {
            self.set_own(None);
            let own = self.serve(i);
            self.set_own(Some(own));
        }
    }

    /// A new instance of widget `i`: the next number, with an empty file (all defaults).
    fn add(&mut self, i: usize) {
        let e = &self.widgets[i];
        let id = (e.ids.iter().rev())
            .find(|d| **d < ELSEWHERE)
            .map_or(1, |d| d + 1);
        let file = units::instance_file(&self.paths.config_home, &e.found.name, id);
        // Only a draft until Save: closing the editor without saving leaves no trace of it.
        let made = self.draft(&file).map(drop);
        match made {
            Ok(()) => {
                self.show(i, Some(id));
                // On a desktop it opens at once, to be dropped where it should go.
                if self.world.mux.is_none() {
                    self.start(i);
                    self.placing = Some((i, id, Instant::now() + PLACE_WAIT));
                }
            }
            Err(err) => self.note(i, &err),
        }
    }

    /// The panel just added has opened: starts its move (draga), for a click to drop it.
    fn place_added(&mut self) {
        let Some((i, id, until)) = self.placing else {
            return;
        };
        let e = self.widgets.get(i).filter(|e| e.id == Some(id));
        let panels = e.map(Entry::panels).unwrap_or_default();
        if e.is_none() || Instant::now() > until {
            self.placing = None;
        } else if let Some(panel) = panels.first() {
            // Not yet catching the request: asked again at the next look.
            if self.world.procs.ask(&[*panel], Ask::Place).is_ok() {
                self.placing = None;
                self.note(i, "click where it goes");
            }
        }
        if self.placing.is_some() {
            self.next_refresh = Instant::now() + SOON;
        }
    }

    /// Removes the shown instance's file, on the second press. Not the first instance, nor
    /// one that runs.
    fn remove(&mut self, i: usize) {
        let e = &mut self.widgets[i];
        if !e.removable() {
            return;
        }
        if !e.confirm {
            e.confirm = true;
            return;
        }
        let file = self.config_path(i);
        let _ = std::fs::remove_file(rammi::config::draft_path(&file));
        match std::fs::remove_file(&file) {
            Ok(()) => self.show(i, None),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => self.show(i, None),
            Err(err) => self.note(i, &err.to_string()),
        }
    }

    fn mtime(&self, i: usize) -> Option<SystemTime> {
        std::fs::metadata(rammi::config::current(&self.config_path(i)))
            .and_then(|m| m.modified())
            .ok()
    }

    /// Widget `i`'s binary and the arguments that pick it (a systm box's name).
    fn binary(&self, i: usize) -> Result<(PathBuf, Vec<String>), String> {
        let e = &self.widgets[i];
        let (program, args) = units::program(&e.found.name);
        let exec = e.found.unit.as_ref().and_then(|u| u.exec.as_deref());
        match self.paths.program.clone() {
            Some(p) => Ok((p, args)),
            None => served::find(&program, exec)
                .map(|p| (p, args))
                .ok_or(format!("no {program} found")),
        }
    }

    /// Starts widget `i`'s binary serving its own settings rows (`--settings-serve`).
    fn serve(&self, i: usize) -> Own {
        let served = self.binary(i).and_then(|(p, mut args)| {
            args.extend([
                "--settings-serve".into(),
                "--config".into(),
                self.config_path(i).display().to_string(),
            ]);
            Served::start(&p, &args)
        });
        Own {
            widget: i,
            served,
            seen: self.mtime(i),
        }
    }

    /// Asks the shown widget's server to apply `ask` to its draft, and its running copies
    /// to work the same row, so the change shows at once.
    fn ask_own(&mut self, ask: &served::Ask) {
        let Some(i) = self.own.as_ref().map(|o| o.widget) else {
            return;
        };
        if let Err(e) = self.draft(&self.config_path(i)) {
            return self.note(i, &e);
        }
        let word = self.row_word(ask);
        let Some(Ok(s)) = self.own.as_mut().map(|o| o.served.as_mut()) else {
            return;
        };
        let result = s.ask(ask);
        let seen = self.mtime(i);
        let Some(own) = self.own.as_mut() else { return };
        own.seen = seen;
        match result {
            Ok(r) => {
                if let Some(err) = r.error {
                    self.note(i, &err);
                } else if let Some(word) = word {
                    self.world.procs.tell(&self.widgets[i].running, &word);
                }
            }
            Err(err) => own.served = Err(err),
        }
        self.refresh();
    }

    /// The `ASK_ROW` request that has a running widget work the row `ask` is about.
    fn row_word(&self, ask: &served::Ask) -> Option<String> {
        let (k, op, arg) = match ask {
            served::Ask::Change(k, dir) => (*k, "change", dir.to_string()),
            served::Ask::Press(k) => (*k, "press", String::new()),
            served::Ask::Text(k, text) => (*k, "text", text.clone()),
        };
        let rows = &self.own.as_ref()?.served.as_ref().ok()?.rows;
        let label = &rows.get(k)?.label;
        let nth = rows[..k].iter().filter(|r| r.label == *label).count();
        Some(format!(
            "{}\t{label}\t{nth}\t{op}\t{arg}",
            rammi::shell::ASK_ROW
        ))
    }

    fn set_own(&mut self, own: Option<Own>) {
        self.own = own;
    }

    fn served_row(&self, k: usize) -> Option<&ServedRow> {
        self.own.as_ref()?.served.as_ref().ok()?.rows.get(k)
    }

    pub fn items(&self, page: Page) -> Vec<Item> {
        // Always there, so the rows under them don't move when they're needed.
        let mut v = vec![Item::Save, Item::Discard];
        match page {
            Page::Shared => match &self.shared {
                Ok(_) => {
                    v.extend((0..keys::shared().len()).map(Item::Shared));
                    v.push(Item::PaneHeading);
                    v.extend((0..keys::PANE.len()).map(Item::Pane));
                }
                Err(_) => v.push(Item::SharedBad),
            },
            Page::Widget(i) => {
                let Some(e) = self.widgets.get(i) else {
                    return v;
                };
                if e.id.is_some_and(|d| d < ELSEWHERE) {
                    v.push(Item::Name);
                }
                v.push(Item::Instance);
                v.push(Item::Add);
                if e.id.is_none() {
                    return v;
                }
                if e.id.is_some_and(|d| d > 1 && d < ELSEWHERE) {
                    v.push(Item::Remove);
                }
                v.push(Item::State);
                if e.running() {
                    v.push(Item::Mark);
                }
                match &e.doc {
                    Ok(doc) => {
                        v.extend((0..keys::OWN.len()).map(Item::Own));
                        if !doc.present("colors", COLOR_KEYS).is_empty() {
                            v.push(Item::OwnColors);
                        }
                        v.push(Item::Look);
                        if e.own_look() {
                            v.extend((0..keys::PANE.len()).map(Item::OwnPane));
                        }
                    }
                    Err(_) => v.push(Item::OwnBad),
                }
                match self.own.as_ref().filter(|o| o.widget == i) {
                    Some(Own { served: Ok(s), .. }) => {
                        v.extend((0..s.rows.len()).map(Item::Served));
                    }
                    Some(_) => v.push(Item::ServedNote),
                    None => {}
                }
                v.extend([Item::RunHeading, Item::Run, Item::Place]);
                if self.world.mux.is_some() {
                    v.push(Item::Beside);
                }
            }
        }
        v
    }

    pub fn row(&self, page: Page, item: Item) -> Row {
        let now = Instant::now();
        let row = |label: &str, indent: bool, kind: Kind| Row {
            label: label.into(),
            indent,
            child: false,
            kind,
        };
        let action = |text: &str, enabled: bool| Kind::Action {
            text: format!("[ {text} ]"),
            enabled,
        };
        let value = |key: Key, v: Option<toml_edit::Value>, inherit: bool| {
            let text = key.show(v.as_ref(), inherit, &self.themes);
            // The theme's row shows the colors the page ends up with, as swatches.
            let kind = match self.colors(page).filter(|_| key == keys::THEME) {
                Some(c) => {
                    let mut stops = vec![c.border, c.text, c.accent];
                    stops.extend(c.gradient);
                    Kind::Gradient { value: text, stops }
                }
                None => Kind::Value(text),
            };
            row(key.label, true, kind)
        };
        let shared = |key: Key| self.shared.as_ref().ok().and_then(|d| key.read(d));
        let entry = match page {
            Page::Widget(i) => self.widgets.get(i).map(|e| (i, e)),
            Page::Shared => None,
        };
        match (item, entry) {
            (Item::Shared(k), _) => {
                let key = keys::shared()[k];
                value(key, shared(key), false)
            }
            (Item::SharedBad, _) => row("rammi.toml", true, Kind::Info("invalid TOML".into())),
            (Item::PaneHeading, _) => row("Pane", false, Kind::Heading),
            (Item::Pane(k), _) => value(keys::PANE[k], shared(keys::PANE[k]), false),
            (Item::Save, _) => match self.unsaved() {
                0 => row("Changes", true, Kind::Info("none".into())),
                n => row(&format!("● Unsaved ({n})"), true, action("save", true)),
            },
            (Item::Discard, _) => {
                row("Discard them", true, action("discard", self.unsaved() > 0)).child()
            }
            (Item::Name, Some((i, e))) => {
                row("Name", true, Kind::Text(self.shown(i, e.id.unwrap_or(1))))
            }
            (Item::Instance, Some((_, e))) => {
                let name = |id: u32| match self.elsewhere.get(id.wrapping_sub(ELSEWHERE) as usize) {
                    Some((_, file)) if id >= ELSEWHERE => file.display().to_string(),
                    _ => id.to_string(),
                };
                let kind = match e.id {
                    Some(id) if e.ids.len() > 1 => {
                        let at = e.ids.iter().position(|d| *d == id).map_or(0, |a| a + 1);
                        if id < ELSEWHERE {
                            Kind::Value(format!("{id} of {}", e.ids.len()))
                        } else {
                            Kind::Value(format!("{} ({at} of {})", name(id), e.ids.len()))
                        }
                    }
                    Some(id) => Kind::Info(name(id)),
                    None => Kind::Info("none yet".into()),
                };
                row("Instance", true, kind)
            }
            (Item::Add, Some(_)) => row("New instance", true, action("add", true)).child(),
            (Item::Remove, Some((_, e))) => {
                let text = if e.confirm { "sure?" } else { "remove" };
                row("This instance", true, action(text, e.removable())).child()
            }
            (Item::State, Some((_, e))) => row("State", true, Kind::Info(e.state(now))),
            (Item::Mark, _) => row("Which one", true, action("show", true)).child(),
            (Item::Own(k), Some((_, e))) => {
                let key = keys::OWN[k];
                value(key, e.file().and_then(|d| key.read(d)), true)
            }
            (Item::OwnColors, Some((_, e))) => {
                let set = e
                    .file()
                    .map(|d| d.present("colors", COLOR_KEYS).join(" "))
                    .unwrap_or_default();
                row("Own colors", true, Kind::Info(set))
            }
            (Item::Look, Some((_, e))) => {
                let scope = if e.own_look() {
                    keys::OWN_LOOK
                } else {
                    keys::SHARED_LABEL
                };
                row("Pane", true, Kind::Value(scope.into()))
            }
            (Item::OwnPane(k), Some((i, _))) => {
                value(keys::PANE[k], self.own_pane_value(i, keys::PANE[k]), false).child()
            }
            (Item::OwnBad, _) => row("File", true, Kind::Info("invalid TOML".into())),
            (Item::Served(k), _) => self.served_list_row(k),
            (Item::ServedNote, _) => {
                let why = match self.own.as_ref().map(|o| &o.served) {
                    Some(Err(e)) => e.clone(),
                    _ => String::new(),
                };
                row("Settings", true, Kind::Info(why))
            }
            (Item::RunHeading, _) => row("Run", false, Kind::Heading),
            (Item::Run, Some((_, e))) => {
                let (text, can) = if e.running() {
                    ("stop", e.unit_running() || !e.panels().is_empty())
                } else {
                    ("start", true)
                };
                row("Panel", true, action(text, can))
            }
            (Item::Place, Some((_, e))) => {
                row("Place", true, action("move", !e.panels().is_empty()))
            }
            (Item::Beside, Some(_)) => row("Beside", true, action("open", true)),
            _ => row("", true, Kind::Info(String::new())),
        }
    }

    /// The shown widget's served row `k` for the list: its own headings as they are, its
    /// rows indented, and rows only the running widget can use marked so.
    fn served_list_row(&self, k: usize) -> Row {
        let Some(r) = self.served_row(k) else {
            return Row {
                label: String::new(),
                indent: true,
                child: false,
                kind: Kind::Info(String::new()),
            };
        };
        let kind = if r.headless || matches!(r.kind, ServedKind::Heading) {
            r.kind.kind()
        } else {
            Kind::Info(IN_WIDGET.into())
        };
        Row {
            label: r.label.clone(),
            indent: !matches!(r.kind, ServedKind::Heading),
            child: false,
            kind,
        }
    }

    /// ◀ ▶ on a row.
    pub fn change(&mut self, page: Page, item: Item, dir: i8) {
        match (page, item) {
            (Page::Widget(i), Item::Instance) => {
                let e = &self.widgets[i];
                if let Some(at) = e.id.and_then(|d| e.ids.iter().position(|x| *x == d)) {
                    let n = e.ids.len() as i64;
                    let next = e.ids[(at as i64 + dir as i64).rem_euclid(n) as usize];
                    self.show(i, Some(next));
                    self.mark(i);
                }
            }
            (_, Item::Shared(k)) => self.change_shared(keys::shared()[k], dir),
            (_, Item::Pane(k)) => self.change_shared(keys::PANE[k], dir),
            (Page::Widget(i), Item::Own(k)) => self.change_own(i, keys::OWN[k], dir),
            (Page::Widget(i), Item::Look) => self.switch_look(i),
            (Page::Widget(i), Item::OwnPane(k)) => self.change_own_pane(i, keys::PANE[k], dir),
            (_, Item::Served(k)) if self.served_row(k).is_some_and(|r| r.headless) => {
                self.ask_own(&served::Ask::Change(k, dir));
            }
            _ => {}
        }
    }

    /// A click on an action row.
    pub fn press(&mut self, page: Page, item: Item) {
        match (page, item) {
            (_, Item::Save) => {
                if let Err(e) = self.save_all()
                    && let Page::Widget(i) = page
                {
                    self.note(i, &e);
                }
            }
            (_, Item::Discard) => self.discard_all(),
            (_, Item::Served(k)) => {
                let presses = self.served_row(k).is_some_and(|r| {
                    r.headless && matches!(r.kind, ServedKind::Action { enabled: true, .. })
                });
                if presses {
                    self.ask_own(&served::Ask::Press(k));
                }
            }
            (Page::Widget(i), Item::Run) => {
                if self.widgets[i].running() {
                    self.stop(i);
                } else {
                    self.start(i);
                }
            }
            (Page::Widget(i), Item::Add) => self.add(i),
            (Page::Widget(i), Item::Remove) => self.remove(i),
            (Page::Widget(i), Item::Mark) => self.mark(i),
            (Page::Widget(i), Item::Place) => {
                let panels = self.widgets[i].panels();
                let note = match self
                    .world
                    .procs
                    .ask(&panels[..panels.len().min(1)], Ask::Move)
                {
                    Ok(_) => "drag it; Enter places it".to_string(),
                    Err(e) => e,
                };
                self.note(i, &note);
            }
            (Page::Widget(i), Item::Beside) => self.beside(i),
            _ => {}
        }
    }

    /// A text row's text (the widget's own rows).
    pub fn text(&self, item: Item) -> String {
        match item {
            Item::Name => match self.own.as_ref().map(|o| o.widget) {
                Some(i) => self.shown(i, self.widgets[i].id.unwrap_or(1)),
                None => String::new(),
            },
            Item::Served(k) => match self.served_row(k).map(|r| &r.kind) {
                Some(ServedKind::Text { value }) => value.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        }
    }

    pub fn set_text(&mut self, item: Item, text: &str) {
        match item {
            Item::Served(k) => self.ask_own(&served::Ask::Text(k, text.to_string())),
            Item::Name => {
                if let Some(i) = self.own.as_ref().map(|o| o.widget) {
                    self.rename(i, text);
                }
            }
            _ => {}
        }
    }

    /// The table of rammi.toml with the names the user gave: one per instance, by
    /// `name_key`.
    const NAMES: &str = "names";

    /// An instance's key in `[names]`: `omr`, `omr-2`, `systm-cpu-2`.
    fn name_key(widget: &str, id: u32) -> String {
        if id > 1 {
            format!("{widget}-{id}")
        } else {
            widget.to_string()
        }
    }

    /// What instance `id` of widget `i` is called: the name the user gave it, else what
    /// it shows (`music`, `music 2`).
    pub fn shown(&self, i: usize, id: u32) -> String {
        let name = &self.widgets[i].found.name;
        let given = (self.shared.as_ref().ok())
            .and_then(|d| d.get(Some(Self::NAMES), &Self::name_key(name, id)))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let purpose = rammi::names::purpose(name);
        match given {
            Some(g) => g.to_string(),
            None if id > 1 && id < ELSEWHERE => format!("{purpose} {id}"),
            None => purpose.to_string(),
        }
    }

    /// Whether `item` is the page's Theme row.
    pub fn is_theme(&self, item: Item) -> bool {
        match item {
            Item::Shared(k) => keys::shared().get(k) == Some(&keys::THEME),
            Item::Own(k) => keys::OWN.get(k) == Some(&keys::THEME),
            _ => false,
        }
    }

    /// The theme `page` uses, by the name its file (or rammi.toml) gives.
    pub fn theme(&self, page: Page) -> Option<rammi::colors::Theme> {
        let named = |d: &Doc| {
            keys::THEME
                .read(d)
                .and_then(|v| v.as_str().map(str::to_string))
        };
        let own = match page {
            Page::Widget(i) => self.widgets.get(i).and_then(|e| e.file()).and_then(named),
            Page::Shared => None,
        };
        let name = own.or_else(|| self.shared.as_ref().ok().and_then(named))?;
        self.theme_colors.iter().find(|t| t.name == name).cloned()
    }

    /// Where `page`'s theme is chosen: its own file if that names one, else rammi.toml.
    pub fn theme_owner(&self, page: Page) -> Page {
        let own = match page {
            Page::Widget(i) => (self.widgets.get(i).and_then(|e| e.file()))
                .is_some_and(|d| keys::THEME.read(d).is_some()),
            Page::Shared => false,
        };
        if own { page } else { Page::Shared }
    }

    /// Has `page` (a widget's file, or rammi.toml) use the theme `name`. Unsaved like any
    /// change; the running panels take it at once.
    pub fn set_theme(&mut self, page: Page, name: &str) -> Result<(), String> {
        let file = match page {
            Page::Widget(i) if i < self.widgets.len() => self.config_path(i),
            _ => self.paths.shared.clone(),
        };
        let path = self.draft(&file)?;
        let mut doc = Doc::load(&path)?;
        doc.set(keys::THEME.table, keys::THEME.key, name.into());
        doc.save().map_err(|e| e.to_string())?;
        self.reload_all();
        Ok(())
    }

    /// The shown instance of widget `i`, as `shown` names it.
    pub fn shown_page(&self, i: usize) -> String {
        match self.widgets.get(i) {
            Some(e) => self.shown(i, e.id.unwrap_or(1)),
            None => String::new(),
        }
    }

    /// Names widget `i`'s shown instance; no text, or what it is called anyway, clears the
    /// name. Unsaved like any change to rammi.toml.
    fn rename(&mut self, i: usize, text: &str) {
        let e = &self.widgets[i];
        let Some(id) = e.id.filter(|d| *d < ELSEWHERE) else {
            return;
        };
        let key = Self::name_key(&e.found.name, id);
        let purpose = rammi::names::purpose(&e.found.name);
        let plain = if id > 1 {
            format!("{purpose} {id}")
        } else {
            purpose.to_string()
        };
        let text = text.trim();
        let shared = self.paths.shared.clone();
        let result = self.draft(&shared).and_then(|path| {
            let mut doc = Doc::load(&path)?;
            if text.is_empty() || text == plain {
                doc.remove(Some(Self::NAMES), &key);
            } else {
                doc.set(Some(Self::NAMES), &key, text.into());
            }
            doc.save().map_err(|e| e.to_string())
        });
        if let Err(e) = result {
            self.note(i, &e);
        }
        self.refresh();
    }

    /// Steps a key of rammi.toml, read again first so other edits aren't lost.
    fn change_shared(&mut self, key: Key, dir: i8) {
        let shared = self.paths.shared.clone();
        let result = self.draft(&shared).and_then(|path| {
            let mut doc = Doc::load(&path)?;
            let v = key.step(key.read(&doc).as_ref(), dir, false, &self.themes);
            key.write(&mut doc, v);
            doc.save().map_err(|e| e.to_string())
        });
        if result.is_ok() {
            if keys::PANE.contains(&key) {
                // Only the widgets that take this key from rammi.toml.
                let followers: Vec<usize> = (0..self.widgets.len())
                    .filter(|&i| self.widgets[i].running() && self.widgets[i].follows(key))
                    .collect();
                for i in followers {
                    self.look_changed_for(i, key);
                }
                self.look_changed = true;
            } else if key == keys::THEME {
                // Colors are taken at once by every widget that follows the shared theme.
                let followers: Vec<usize> = (0..self.widgets.len())
                    .filter(|&i| self.widgets[i].running() && self.widgets[i].follows(key))
                    .collect();
                for i in followers {
                    self.reload(i);
                }
            } else {
                for i in 0..self.widgets.len() {
                    self.reread(i);
                }
            }
        }
        self.refresh();
    }

    /// The running widget `i`'s pane look changed in `key`: told to reload it, or, for a
    /// key a panel only reads when it starts, to start again in place.
    fn look_changed_for(&mut self, i: usize, key: Key) {
        if !self.widgets[i].running() {
            return;
        }
        if key.live {
            self.reload(i);
        } else {
            self.reread(i);
        }
    }

    /// Asks widget `i`'s running copies to start again in place, reading their whole
    /// config: for a change `reload` doesn't cover.
    fn reread(&mut self, i: usize) {
        if self.widgets[i].all.is_empty() {
            return;
        }
        if let Err(e) = self.world.procs.ask(&self.widgets[i].all, Ask::Reread) {
            self.note(i, &e);
        }
    }

    /// Asks widget `i`'s running copies to read their files again.
    fn reload(&mut self, i: usize) {
        if self.widgets[i].all.is_empty() {
            return;
        }
        if let Err(e) = self.world.procs.ask(&self.widgets[i].all, Ask::Reload) {
            self.note(i, &e);
        }
    }

    /// `key`'s value for widget `i`'s pane: its own, else rammi.toml's.
    fn own_pane_value(&self, i: usize, key: Key) -> Option<toml_edit::Value> {
        let own = self.widgets[i].file().and_then(|d| key.read(d));
        own.or_else(|| self.shared.as_ref().ok().and_then(|d| key.read(d)))
    }

    /// What widget `i`'s panel shows for each `PANE` key, for telling what a switch changes.
    fn pane_shown(&self, i: usize) -> Vec<String> {
        keys::PANE
            .iter()
            .map(|&k| k.show(self.own_pane_value(i, k).as_ref(), false, &self.themes))
            .collect()
    }

    /// Switches widget `i`'s pane between the shared look and its own. To own: `look =
    /// "own"` and rammi.toml's current look copied in (the defaults for keys it leaves
    /// out), so the widget looks the same until a row changes. To shared: those keys go,
    /// and the rest of its file (place, size, settings) stays.
    fn switch_look(&mut self, i: usize) {
        let own = self.widgets[i].own_look();
        let before = self.pane_shown(i);
        let path = match self.draft(&self.config_path(i)) {
            Ok(p) => p,
            Err(e) => return self.note(i, &e),
        };
        let shared = self.shared.as_ref().ok();
        let result = Doc::load(&path).and_then(|mut doc| {
            if own {
                doc.remove(Some(keys::LOOK_TABLE), keys::LOOK_KEY);
                for k in keys::PANE {
                    k.write(&mut doc, None);
                }
            } else {
                doc.set(
                    Some(keys::LOOK_TABLE),
                    keys::LOOK_KEY,
                    keys::OWN_LOOK.into(),
                );
                for k in keys::PANE {
                    if k.is_set(&doc) {
                        continue;
                    }
                    match shared.and_then(|d| d.item(k.table, k.key)) {
                        // A `[panel.aberration]` table comes over inline, without
                        // rammi.toml's comments.
                        Some(item) => match item.clone().into_value() {
                            Ok(mut v) => {
                                v.decor_mut().clear();
                                doc.put(k.table, k.key, toml_edit::Item::Value(v));
                            }
                            Err(item) => doc.put(k.table, k.key, item),
                        },
                        None => k.write(&mut doc, Some(k.default(&self.themes))),
                    }
                }
            }
            doc.save().map_err(|e| e.to_string())
        });
        if let Err(err) = result {
            self.note(i, &err);
            return;
        }
        self.refresh();
        let after = self.pane_shown(i);
        for (n, &k) in keys::PANE.iter().enumerate() {
            if !k.live && before[n] != after[n] {
                self.look_changed_for(i, k);
            }
        }
        self.reload(i);
    }

    /// Steps a key of widget `i`'s own pane look, from what it shows now.
    fn change_own_pane(&mut self, i: usize, key: Key, dir: i8) {
        let now = self.own_pane_value(i, key);
        let path = match self.draft(&self.config_path(i)) {
            Ok(p) => p,
            Err(e) => return self.note(i, &e),
        };
        let result = Doc::load(&path).and_then(|mut doc| {
            let v = key.step(now.as_ref(), dir, false, &self.themes);
            key.write(&mut doc, v);
            doc.save().map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => self.look_changed_for(i, key),
            Err(err) => self.note(i, &err),
        }
        self.refresh();
    }

    /// Steps a key of a widget's own file; "shared" removes it. The theme is taken at once
    /// by the running widget; other keys once it restarts.
    fn change_own(&mut self, i: usize, key: Key, dir: i8) {
        let path = match self.draft(&self.config_path(i)) {
            Ok(p) => p,
            Err(e) => return self.note(i, &e),
        };
        let result = Doc::load(&path).and_then(|mut doc| {
            let v = key.step(key.read(&doc).as_ref(), dir, true, &self.themes);
            key.write(&mut doc, v);
            doc.save().map_err(|e| e.to_string())
        });
        match result {
            Ok(()) if key == keys::THEME => self.reload(i),
            Ok(()) => self.reread(i),
            Err(err) => self.note(i, &err),
        }
        self.refresh();
    }

    fn unit_act(&mut self, i: usize, verb: &str, doing: &str) {
        let unit = units::unit(&self.widgets[i].found.name);
        match self.world.sc.act(verb, &unit) {
            Ok(()) => self.note(i, doing),
            Err(e) => self.note(i, &e),
        }
        self.next_refresh = Instant::now() + SOON;
    }

    /// Starts widget `i` as a desktop panel: its unit if it has one, else its binary.
    fn start(&mut self, i: usize) {
        if self.widgets[i].unit().is_some() {
            return self.unit_act(i, "start", "starting");
        }
        let started = self
            .run_args(i)
            .and_then(|(p, args)| self.world.launch.panel(&p, &args));
        match started {
            Ok(()) => self.note(i, "starting"),
            Err(e) => self.note(i, &e),
        }
        self.next_refresh = Instant::now() + SOON;
    }

    /// Stops widget `i`: its unit, or the panels started without one.
    fn stop(&mut self, i: usize) {
        if self.widgets[i].unit_running() {
            return self.unit_act(i, "stop", "stopping");
        }
        let note = match self.world.procs.ask(&self.widgets[i].panels(), Ask::Close) {
            Ok(_) => "stopping".to_string(),
            Err(e) => e,
        };
        self.note(i, &note);
        self.next_refresh = Instant::now() + SOON;
    }

    /// Opens widget `i` in a pane beside the editor's.
    fn beside(&mut self, i: usize) {
        let Some(mux) = self.world.mux else { return };
        let opened = self
            .run_args(i)
            .and_then(|(p, args)| self.world.launch.beside(mux, &p, &args));
        let note = match opened {
            Ok(()) => "opened beside".to_string(),
            Err(e) => e,
        };
        self.note(i, &note);
        self.next_refresh = Instant::now() + SOON;
    }

    fn note(&mut self, i: usize, text: &str) {
        self.widgets[i].note = Some((text.into(), Instant::now() + NOTE));
    }

    /// Tells every running widget to read its files again; how many were told.
    pub fn reload_all(&mut self) -> usize {
        self.refresh();
        let all: Vec<Instance> = self
            .widgets
            .iter()
            .flat_map(|e| e.all.iter().copied())
            .collect();
        self.world.procs.ask(&all, Ask::Reload).unwrap_or(0)
    }

    /// The colors the page's widget shows, layered as rammi does: its file's `[colors]`
    /// over rammi.toml's (a file naming a theme drops the colors under it), over the theme.
    pub fn colors(&self, page: Page) -> Option<rammi::colors::Resolved> {
        let table = |d: &Doc| -> toml::Table {
            let t: toml::Table = d.doc.to_string().parse().unwrap_or_default();
            match t.get("colors") {
                Some(toml::Value::Table(c)) => c.clone(),
                _ => toml::Table::new(),
            }
        };
        let mut t = self.shared.as_ref().map(table).unwrap_or_default();
        if let Page::Widget(i) = page {
            let own = table(self.widgets.get(i)?.file()?);
            if own.contains_key("theme") {
                t = own;
            } else {
                t.extend(own);
            }
        }
        let theme = t
            .get("theme")
            .and_then(|v| v.as_str())
            .and_then(|name| self.theme_colors.iter().find(|th| th.name == name))
            .and_then(|th| toml::Table::try_from(&th.colors).ok());
        for (k, v) in theme.into_iter().flatten().filter(|(k, _)| k != "theme") {
            t.entry(k).or_insert(v);
        }
        let mut c: rammi::colors::Colors = t.try_into().ok()?;
        c.normalize();
        Some(c.resolve())
    }

    /// What the page's widget is and where it runs, for the space beside the rows.
    pub fn about(&self, page: Page) -> Vec<String> {
        match page {
            Page::Shared => vec![
                "What every panel shares.".into(),
                self.paths.shared.display().to_string(),
            ],
            Page::Widget(i) => {
                let Some(e) = self.widgets.get(i) else {
                    return Vec::new();
                };
                let mut v = vec![
                    format!("{}: {}", self.shown_page(i), e.state(Instant::now())),
                    self.config_path(i).display().to_string(),
                ];
                v.push(match e.unit() {
                    Some(u) if u.enabled() => "starts at login".into(),
                    Some(_) => "has a unit, not enabled".into(),
                    None => "no unit: `rammi setup enable` makes one".into(),
                });
                v
            }
        }
    }

    /// When to look again without input.
    pub fn wake(&self) -> Instant {
        let notes = self
            .widgets
            .iter()
            .filter_map(|e| e.note.as_ref().map(|n| n.1))
            .filter(|t| *t > Instant::now());
        notes
            .chain([self.next_refresh])
            .min()
            .expect("one at least")
    }

    pub fn tick(&mut self) {
        if Instant::now() >= self.next_refresh {
            self.refresh();
        }
    }
}

impl Drop for Board {
    /// The editor ends: changes not saved are dropped, and the widgets go back to their
    /// files.
    fn drop(&mut self) {
        if !self.drafts.is_empty() {
            self.discard_all();
        }
    }
}

/// `~/.config` as rammi finds it (`$XDG_CONFIG_HOME`, else `$HOME/.config`).
pub fn config_home() -> PathBuf {
    let probe = rammi::config::default_path("x");
    probe
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::files::tests::RAMMI_TOML;
    use crate::units::tests::{Fake, Log, SentLog, StartLog, Started, fake_procs, process};

    pub const TIMI: &str = "size = \"large\"\n\n[colors]\ntheme = \"nord\"\naccent = \"#ffffff\"\n\n[panel]\nx = 10\ny = 20\n";

    /// What a test board's world was asked to do.
    pub struct Logs {
        pub acts: Log,
        pub sent: SentLog,
        pub started: StartLog,
        pub procs_root: PathBuf,
    }

    /// A board over scratch files under `home` (rammi.toml, timi's file), `units` from a
    /// fake systemctl, a fake `/proc`, and the fake widget binary for every widget.
    pub fn board(home: &Path, units: &[(&str, &str, &str)]) -> (Board, Logs) {
        std::fs::create_dir_all(home.join("rammi")).unwrap();
        std::fs::create_dir_all(home.join("timi")).unwrap();
        let fake = Fake::with(units);
        let acts = fake.acts.clone();
        let (procs, sent) = fake_procs(home);
        std::fs::create_dir_all(&procs.proc).unwrap();
        let started = StartLog::default();
        let paths = Paths {
            shared: home.join("rammi.toml"),
            config_home: home.to_path_buf(),
            program: Some(crate::served::tests::fake_widget(home)),
        };
        let world = World {
            sc: Box::new(fake),
            procs,
            launch: Box::new(Started(started.clone())),
            mux: Some(Mux::Tmux),
        };
        let logs = Logs {
            acts,
            sent,
            started,
            procs_root: home.to_path_buf(),
        };
        (Board::new(paths, world), logs)
    }

    fn scratch(name: &str) -> PathBuf {
        let home = crate::files::tests::scratch(name);
        std::fs::write(home.join("rammi.toml"), RAMMI_TOML).unwrap();
        std::fs::create_dir_all(home.join("timi")).unwrap();
        std::fs::write(home.join("timi/config.toml"), TIMI).unwrap();
        home
    }

    /// SigCgt of a widget that catches SIGUSR1 and SIGUSR2.
    const BOTH_HOOKS: &str = "0000000000000a00";

    fn timi(b: &Board) -> Page {
        Page::Widget(b.names().iter().position(|n| *n == "timi").unwrap())
    }

    fn label(b: &Board, page: Page, item: Item) -> (String, Kind) {
        let r = b.row(page, item);
        (r.label, r.kind)
    }

    fn words() -> Vec<(u32, String)> {
        crate::units::tests::WORDS.with_borrow_mut(std::mem::take)
    }

    #[test]
    fn a_shared_change_is_a_draft_until_saved() {
        let home = scratch("b-shared");
        let (mut b, logs) = board(&home, &[]);
        process(&b.world.procs, 200, &["timi", "--in-panel"], BOTH_HOOKS);
        b.refresh();
        assert_eq!(
            label(&b, Page::Shared, Item::Save).1,
            Kind::Info("none".into())
        );
        b.change(Page::Shared, Item::Shared(3), 1);
        b.change(Page::Shared, Item::Pane(0), -1);
        let changed = RAMMI_TOML
            .replace("tint = 0.35  # see-through", "tint = 0.3  # see-through")
            .replace("threads = 0", "threads = 1");
        let shared = home.join("rammi.toml");
        let draft = rammi::config::draft_path(&shared);
        // The file is as it was; the running widget is told to take the draft.
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), RAMMI_TOML);
        assert_eq!(std::fs::read_to_string(&draft).unwrap(), changed);
        assert!(!logs.sent.borrow().is_empty());
        assert!(logs.sent.borrow().iter().all(|(pid, _)| *pid == 200));
        assert_eq!(b.unsaved(), 1);
        assert_eq!(label(&b, Page::Shared, Item::Save).0, "● Unsaved (1)");
        b.press(Page::Shared, Item::Save);
        assert_eq!(std::fs::read_to_string(&shared).unwrap(), changed);
        assert!(!draft.exists());
        assert_eq!(b.unsaved(), 0);
        assert!(logs.acts.borrow().is_empty(), "nothing is restarted");
    }

    #[test]
    fn discarding_drops_the_drafts_and_the_running_read_their_files_again() {
        let home = scratch("b-discard");
        let (mut b, logs) = board(&home, &[]);
        process(&b.world.procs, 200, &["timi", "--in-panel"], BOTH_HOOKS);
        b.refresh();
        let page = timi(&b);
        b.change(page, Item::Own(1), 1);
        let file = home.join("timi/config.toml");
        assert!(rammi::config::draft_path(&file).is_file());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), TIMI);
        assert_eq!(b.unsaved(), 1);
        logs.sent.borrow_mut().clear();
        b.press(page, Item::Discard);
        assert!(!rammi::config::draft_path(&file).exists());
        assert_eq!(b.unsaved(), 0);
        assert_eq!(*logs.sent.borrow(), [(200, Ask::Reread)]);
    }

    #[test]
    fn an_editor_that_ends_leaves_no_draft_and_one_left_behind_is_adopted() {
        let home = scratch("b-ended");
        let file = home.join("timi/config.toml");
        let draft = rammi::config::draft_path(&file);
        {
            let (mut b, _) = board(&home, &[]);
            let page = timi(&b);
            b.change(page, Item::Own(1), 1);
            assert!(draft.is_file());
        }
        assert!(!draft.exists(), "dropped with the editor");
        rammi::config::write_atomic(&draft, "theme = \"dracula\"\n").unwrap();
        let (mut b, _) = board(&home, &[]);
        assert_eq!(b.unsaved(), 1);
        b.save_all().unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "theme = \"dracula\"\n"
        );
    }

    #[test]
    fn a_widgets_page_has_its_file_its_own_rows_and_running_it() {
        let home = scratch("b-widget");
        let (mut b, logs) = board(&home, &[]);
        let page = timi(&b);
        b.enter(Some(page));
        let items = b.items(page);
        assert_eq!(
            items[..7],
            [
                Item::Save,
                Item::Discard,
                Item::Name,
                Item::Instance,
                Item::Add,
                Item::State,
                Item::Own(0)
            ]
        );
        assert!(items.contains(&Item::OwnColors) && items.contains(&Item::Served(0)));
        assert!(items.ends_with(&[Item::Run, Item::Place, Item::Beside]));
        assert_eq!(label(&b, page, Item::State).1, Kind::Info("stopped".into()));
        // The theme, with the page's colors as swatches: border, text, accent, gradient.
        assert!(b.is_theme(Item::Own(0)));
        let Kind::Gradient { value, stops } = label(&b, page, Item::Own(0)).1 else {
            panic!("the theme's row shows swatches");
        };
        assert_eq!(value, "nord");
        let c = b.colors(page).unwrap();
        assert_eq!(stops[..3], [c.border, c.text, c.accent]);
        assert_eq!(stops[3..], c.gradient[..]);
        assert_eq!(b.theme(page).map(|t| t.name), Some("nord".to_string()));

        // No unit: started as a panel from its binary, and beside in the multiplexer.
        b.press(page, Item::Run);
        b.press(page, Item::Beside);
        let started = logs.started.borrow();
        assert_eq!(started.len(), 2);
        assert_eq!(
            (started[0].0.as_str(), started[1].0.as_str()),
            ("panel", "beside")
        );
        assert!(logs.acts.borrow().is_empty());
    }

    #[test]
    fn instances_are_listed_added_run_on_their_own_file_and_removed() {
        let home = scratch("b-inst");
        let (mut b, logs) = board(&home, &[]);
        let omr = Page::Widget(b.names().iter().position(|n| *n == "omr").unwrap());
        // Nothing of omr yet: only the way to add one.
        assert_eq!(
            b.items(omr),
            [Item::Save, Item::Discard, Item::Instance, Item::Add]
        );
        assert_eq!(
            label(&b, omr, Item::Instance).1,
            Kind::Info("none yet".into())
        );
        b.press(omr, Item::Add);
        // A draft until Save.
        assert!(!home.join("omr/config.toml").exists());
        assert!(rammi::config::draft_path(&home.join("omr/config.toml")).is_file());
        assert_eq!(label(&b, omr, Item::Instance).1, Kind::Info("1".into()));
        assert!(!b.items(omr).contains(&Item::Remove), "the first stays");
        b.press(omr, Item::Add);
        assert_eq!(b.unsaved(), 2);
        b.press(omr, Item::Save);
        assert!(home.join("omr/config.toml").exists() && home.join("omr/2.toml").exists());
        assert_eq!(
            label(&b, omr, Item::Instance).1,
            Kind::Value("2 of 2".into())
        );
        // The second runs on its own file, and is told apart from the first by it.
        b.press(omr, Item::Run);
        let file = home.join("omr/2.toml").display().to_string();
        assert_eq!(
            logs.started.borrow()[0].2,
            ["--config".to_string(), file.clone()]
        );
        process(&b.world.procs, 300, &["omr", "--in-panel"], BOTH_HOOKS);
        process(
            &b.world.procs,
            301,
            &["omr", "--in-panel", "--config", &file],
            BOTH_HOOKS,
        );
        b.refresh();
        b.press(omr, Item::Run);
        assert_eq!(*logs.sent.borrow(), [(301, Ask::Close)]);
        b.change(omr, Item::Instance, 1);
        assert_eq!(
            label(&b, omr, Item::Instance).1,
            Kind::Value("1 of 2".into())
        );
        b.change(omr, Item::Instance, 1);
        std::fs::remove_dir_all(b.world.procs.proc.join("301")).unwrap();
        b.refresh();
        // Removed on the second press, once stopped.
        b.press(omr, Item::Remove);
        assert!(home.join("omr/2.toml").exists());
        b.press(omr, Item::Remove);
        assert!(!home.join("omr/2.toml").exists());
        assert_eq!(label(&b, omr, Item::Instance).1, Kind::Info("1".into()));
        let _ = logs.procs_root;
    }

    #[test]
    fn on_a_desktop_an_added_instance_opens_and_is_placed_once_it_is_up() {
        let home = scratch("b-addplace");
        let (mut b, logs) = board(&home, &[]);
        b.world.mux = None;
        let omr = Page::Widget(b.names().iter().position(|n| *n == "omr").unwrap());
        b.press(omr, Item::Add);
        assert_eq!(logs.started.borrow()[0].0, "panel");
        assert!(logs.sent.borrow().is_empty(), "not up yet");
        process(&b.world.procs, 400, &["omr", "--in-panel"], BOTH_HOOKS);
        b.refresh();
        assert_eq!(*logs.sent.borrow(), [(400, Ask::Place)]);
        b.refresh();
        assert_eq!(logs.sent.borrow().len(), 1, "asked once");
        let _ = logs.procs_root;
    }

    #[test]
    fn a_running_panel_is_reloaded_moved_and_stopped_by_signal() {
        let home = scratch("b-run");
        let (mut b, logs) = board(&home, &[]);
        process(&b.world.procs, 200, &["timi", "--in-panel"], BOTH_HOOKS);
        process(&b.world.procs, 201, &["timi"], BOTH_HOOKS);
        b.refresh();
        let page = timi(&b);
        assert_eq!(label(&b, page, Item::State).1, Kind::Info("running".into()));
        // The theme is taken at once, by the panel and the pane.
        b.change(page, Item::Own(0), 1);
        assert_eq!(
            *logs.sent.borrow(),
            [(200, Ask::Reload), (201, Ask::Reload)]
        );
        assert_eq!(label(&b, page, Item::State).1, Kind::Info("running".into()));
        // The frame is read at the start: they start again in place.
        logs.sent.borrow_mut().clear();
        b.change(page, Item::Own(1), 1);
        assert_eq!(
            *logs.sent.borrow(),
            [(200, Ask::Reread), (201, Ask::Reread)]
        );
        assert_eq!(label(&b, page, Item::State).1, Kind::Info("running".into()));
        logs.sent.borrow_mut().clear();
        b.press(page, Item::Place);
        b.press(page, Item::Run);
        assert_eq!(*logs.sent.borrow(), [(200, Ask::Move), (200, Ask::Close)]);
        let _ = logs.procs_root;
    }

    #[test]
    fn a_copy_on_another_file_is_an_instance_named_by_it() {
        let home = scratch("b-elsewhere");
        let (mut b, logs) = board(&home, &[]);
        process(&b.world.procs, 200, &["timi", "--in-panel"], BOTH_HOOKS);
        process(
            &b.world.procs,
            300,
            &["timi", "--in-panel", "--config", "/tmp/bench/timi.toml"],
            BOTH_HOOKS,
        );
        b.refresh();
        let page = timi(&b);
        b.change(page, Item::Instance, 1);
        assert_eq!(
            label(&b, page, Item::Instance).1,
            Kind::Value("/tmp/bench/timi.toml (2 of 2)".into())
        );
        assert!(!b.items(page).contains(&Item::Remove));
        b.press(page, Item::Place);
        // Switching to it lit its frame up; Place then moves it.
        assert_eq!(*logs.sent.borrow(), [(300, Ask::Mark), (300, Ask::Move)]);
        let _ = logs.procs_root;
    }

    #[test]
    fn a_unit_is_started_and_stopped_through_systemctl() {
        let home = scratch("b-unit");
        let (mut b, logs) = board(&home, &[("timi", "disabled", "inactive")]);
        let page = timi(&b);
        b.press(page, Item::Run);
        assert_eq!(
            *logs.acts.borrow(),
            [("start".to_string(), "rammi-timi.service".to_string())]
        );
        assert!(logs.started.borrow().is_empty());
        assert!(b.about(page).iter().any(|l| l.contains("not enabled")));
    }

    #[test]
    fn a_widgets_own_rows_come_from_it_and_text_goes_back() {
        let home = scratch("b-own");
        let (mut b, _) = board(&home, &[]);
        let page = timi(&b);
        b.enter(Some(page));
        let rows: Vec<Row> = b
            .items(page)
            .into_iter()
            .filter(|i| matches!(i, Item::Served(_)))
            .map(|i| b.row(page, i))
            .collect();
        assert!(!rows.is_empty());
        b.enter(Some(Page::Shared));
        assert!(!b.items(page).iter().any(|i| matches!(i, Item::Served(_))));
    }

    #[test]
    fn a_change_to_an_own_row_is_drafted_and_worked_live_by_the_running() {
        let home = scratch("b-ownlive");
        let (mut b, _) = board(&home, &[]);
        process(&b.world.procs, 200, &["timi", "--in-panel"], BOTH_HOOKS);
        b.refresh();
        let page = timi(&b);
        b.enter(Some(page));
        words();
        b.change(page, Item::Served(0), 1);
        assert!(rammi::config::draft_path(&home.join("timi/config.toml")).is_file());
        assert_eq!(
            words(),
            [(
                200,
                format!("{}\tCount\t0\tchange\t1", rammi::shell::ASK_ROW)
            )]
        );
    }

    #[test]
    fn the_pages_colors_are_the_widgets_over_the_shared() {
        let home = scratch("b-colors");
        let (b, _) = board(&home, &[]);
        let own = b.colors(timi(&b)).unwrap();
        assert_eq!(
            own.accent,
            rammi::color::parse_color_text("#ffffff").unwrap()
        );
        let nord = rammi::color::parse_color_text("#88c0d0").unwrap();
        assert_eq!(own.border, nord, "the rest from its theme");
        let shared = b.colors(Page::Shared).unwrap();
        assert_eq!(
            shared.border,
            rammi::color::parse_color_text("#ff40b6").unwrap()
        );
    }
}
