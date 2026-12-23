//! What the list shows: the processes matching the filter, sorted (or as a tree, siblings
//! sorted), and which columns fit the width.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use unicode_width::UnicodeWidthStr;

use crate::procs::Proc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Cpu,
    Mem,
    Pid,
    Name,
}

impl SortBy {
    pub const ALL: &[SortBy] = &[SortBy::Cpu, SortBy::Mem, SortBy::Pid, SortBy::Name];

    pub fn name(self) -> &'static str {
        match self {
            SortBy::Cpu => "cpu",
            SortBy::Mem => "memory",
            SortBy::Pid => "pid",
            SortBy::Name => "name",
        }
    }

    /// CPU and memory biggest first, pid and name ascending; ties by pid.
    fn cmp(self, a: &Proc, b: &Proc) -> Ordering {
        let by = match self {
            SortBy::Cpu => b.cpu.total_cmp(&a.cpu).then(b.rss.cmp(&a.rss)),
            SortBy::Mem => b.rss.cmp(&a.rss).then(b.cpu.total_cmp(&a.cpu)),
            SortBy::Pid => Ordering::Equal,
            SortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        };
        by.then(a.pid.cmp(&b.pid))
    }
}

/// Whether `p` matches the filter: every word in its name, command line, user or pid,
/// ignoring case.
pub fn matches(p: &Proc, filter: &str) -> bool {
    let hay = format!("{} {} {} {}", p.name, p.cmd, p.user, p.pid).to_lowercase();
    filter
        .to_lowercase()
        .split_whitespace()
        .all(|w| hay.contains(w))
}

/// A row of the list: the process (an index into the sample) and, in a tree, the lines
/// drawn before its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: usize,
    pub prefix: String,
}

pub fn lines(procs: &[Proc], filter: &str, by: SortBy, tree: bool) -> Vec<Line> {
    let shown: Vec<usize> = (0..procs.len())
        .filter(|&i| matches(&procs[i], filter))
        .collect();
    if tree {
        return tree_lines(procs, &shown, by);
    }
    let mut shown = shown;
    shown.sort_by(|&a, &b| by.cmp(&procs[a], &procs[b]));
    shown
        .into_iter()
        .map(|at| Line {
            at,
            prefix: String::new(),
        })
        .collect()
}

/// The processes in `shown` and their ancestors, each under its parent; siblings sorted.
fn tree_lines(procs: &[Proc], shown: &[usize], by: SortBy) -> Vec<Line> {
    let index: HashMap<u32, usize> = procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
    let mut keep: HashSet<usize> = HashSet::new();
    for &i in shown {
        let mut at = Some(i);
        while let Some(i) = at {
            if !keep.insert(i) {
                break;
            }
            at = index.get(&procs[i].ppid).copied().filter(|&p| p != i);
        }
    }
    let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
    let mut roots = Vec::new();
    for &i in &keep {
        let p = &procs[i];
        match index.get(&p.ppid) {
            Some(&parent) if parent != i && keep.contains(&parent) => {
                children.entry(p.ppid).or_default().push(i)
            }
            _ => roots.push(i),
        }
    }
    let sort = |v: &mut Vec<usize>| v.sort_by(|&a, &b| by.cmp(&procs[a], &procs[b]));
    sort(&mut roots);
    for v in children.values_mut() {
        sort(v);
    }
    // Processes whose parents form a loop (pids reused while scanning) start trees too.
    let mut rest: Vec<usize> = keep.iter().copied().collect();
    sort(&mut rest);
    let mut out = Vec::with_capacity(keep.len());
    let mut seen = HashSet::new();
    for start in roots.into_iter().chain(rest) {
        // Depth first: (process, its prefix, the prefix its children continue).
        let mut stack = vec![(start, String::new(), String::new())];
        while let Some((i, prefix, below)) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            out.push(Line { at: i, prefix });
            if let Some(kids) = children.get(&procs[i].pid) {
                for (n, &k) in kids.iter().enumerate().rev() {
                    let last = n + 1 == kids.len();
                    let (mark, more) = if last {
                        ("└─", "  ")
                    } else {
                        ("├─", "│ ")
                    };
                    stack.push((k, format!("{below}{mark}"), format!("{below}{more}")));
                }
            }
        }
    }
    out
}

/// A column of the list, in screen order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Pid,
    Name,
    Cmd,
    Threads,
    User,
    Mem,
    Cpu,
    /// A small CPU meter.
    Bar,
}

impl Col {
    const ORDER: &[Col] = &[
        Col::Pid,
        Col::Name,
        Col::Cmd,
        Col::Threads,
        Col::User,
        Col::Mem,
        Col::Cpu,
        Col::Bar,
    ];
    /// Left out first as the list narrows; the name, memory and CPU stay.
    const DROP: &[Col] = &[Col::Threads, Col::Cmd, Col::Bar, Col::User, Col::Pid];

    pub fn header(self) -> &'static str {
        match self {
            Col::Pid => "Pid",
            Col::Name => "Name",
            Col::Cmd => "Command",
            Col::Threads => "Thr",
            Col::User => "User",
            Col::Mem => "Mem",
            Col::Cpu => "Cpu%",
            Col::Bar => "",
        }
    }

    /// Numbers line up at the right.
    pub fn right(self) -> bool {
        matches!(self, Col::Pid | Col::Threads | Col::Mem | Col::Cpu)
    }

    /// The sort a click on the header picks.
    pub fn sort(self) -> Option<SortBy> {
        match self {
            Col::Pid => Some(SortBy::Pid),
            Col::Name => Some(SortBy::Name),
            Col::Mem => Some(SortBy::Mem),
            Col::Cpu | Col::Bar => Some(SortBy::Cpu),
            _ => None,
        }
    }

    /// The width it needs; the command's and the user's are their least.
    fn width(self, pid_w: u16) -> u16 {
        match self {
            Col::Pid => pid_w,
            Col::Name => 15,
            Col::Cmd => 8,
            Col::Threads => 3,
            Col::User => USER_MIN,
            Col::Mem | Col::Cpu | Col::Bar => 5,
        }
    }
}

/// The user column's least and most cells.
const USER_MIN: u16 = 8;
const USER_MAX: u16 = 12;

/// The columns that fit `width` cells (a space between each) and their widths. Columns
/// drop in `Col::DROP` order, then the name narrows; the room left over goes to the user, up
/// to `user_w`, then to the command, or without one (a tree has none) to the name. `pid_w`:
/// the longest pid's digits.
pub fn layout(width: u16, pid_w: u16, user_w: u16, tree: bool) -> Vec<(Col, u16)> {
    let mut cols: Vec<Col> = Col::ORDER
        .iter()
        .copied()
        .filter(|&c| !(tree && c == Col::Cmd))
        .collect();
    let need = |cols: &[Col]| -> u16 {
        cols.iter().map(|c| c.width(pid_w)).sum::<u16>() + cols.len() as u16 - 1
    };
    for drop in Col::DROP {
        if need(&cols) <= width {
            break;
        }
        cols.retain(|c| c != drop);
    }
    let mut out: Vec<(Col, u16)> = cols.iter().map(|&c| (c, c.width(pid_w))).collect();
    let mut total = need(&cols);
    if let Some((_, w)) = out.iter_mut().find(|(c, _)| *c == Col::User) {
        let more = user_w.saturating_sub(*w).min(width.saturating_sub(total));
        *w += more;
        total += more;
    }
    let grow = if cols.contains(&Col::Cmd) {
        Col::Cmd
    } else {
        Col::Name
    };
    for (c, w) in &mut out {
        if *c == grow {
            *w = if total <= width {
                *w + (width - total)
            } else {
                w.saturating_sub(total - width)
            };
        }
    }
    out.retain(|&(_, w)| w > 0);
    out
}

/// Digits of the largest pid, at least the header's three.
pub fn pid_width(procs: &[Proc]) -> u16 {
    let max = procs.iter().map(|p| p.pid).max().unwrap_or(0);
    (max.to_string().len() as u16).max(3)
}

/// Cells for the longest user name, within the column's limits.
pub fn user_width(procs: &[Proc]) -> u16 {
    let max = procs.iter().map(|p| p.user.width()).max().unwrap_or(0);
    (max as u16).clamp(USER_MIN, USER_MAX)
}

/// `12.3`, `100`, `0.0`: CPU % in five cells.
pub fn cpu_text(pct: f64) -> String {
    if pct < 99.95 {
        format!("{pct:.1}")
    } else {
        format!("{pct:.0}")
    }
}

/// `1.9G`, `89G`, `219M`, `512K`: memory in five cells, binary units like btop.
pub fn mem_text(b: u64) -> String {
    let units = [
        ("T", 1u64 << 40),
        ("G", 1 << 30),
        ("M", 1 << 20),
        ("K", 1 << 10),
    ];
    for (name, size) in units {
        let v = b as f64 / size as f64;
        if v >= 0.95 {
            return if v < 9.95 {
                format!("{v:.1}{name}")
            } else {
                format!("{v:.0}{name}")
            };
        }
    }
    if b == 0 { "0".into() } else { format!("{b}B") }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn proc(pid: u32, ppid: u32, name: &str, cpu: f64, rss: u64) -> Proc {
        Proc {
            pid,
            ppid,
            name: name.into(),
            cmd: format!("/usr/bin/{name} --flag"),
            user: if pid < 100 { "root" } else { "alex" }.into(),
            uid: if pid < 100 { 0 } else { 1000 },
            threads: 1,
            state: 'S',
            rss,
            cpu,
            start: u64::from(pid) * 10,
        }
    }

    pub fn sample() -> Vec<Proc> {
        vec![
            proc(1, 0, "systemd", 0.0, 12 << 20),
            proc(2, 0, "kthreadd", 0.0, 0),
            proc(30, 2, "kworker/0:1", 0.5, 0),
            proc(400, 1, "kitty", 3.0, 300 << 20),
            proc(410, 400, "fish", 0.0, 9 << 20),
            proc(420, 410, "cargo", 12.0, 80 << 20),
            proc(430, 420, "rustc", 95.5, 1 << 30),
            proc(440, 1, "firefox", 7.0, 2 << 30),
        ]
    }

    fn order(procs: &[Proc], ls: &[Line]) -> Vec<u32> {
        ls.iter().map(|l| procs[l.at].pid).collect()
    }

    #[test]
    fn sorts_by_each_key() {
        let p = sample();
        let by = |s| order(&p, &lines(&p, "", s, false));
        assert_eq!(by(SortBy::Cpu), [430, 420, 440, 400, 30, 1, 410, 2]);
        assert_eq!(by(SortBy::Mem), [440, 430, 400, 420, 1, 410, 30, 2]);
        assert_eq!(by(SortBy::Pid), [1, 2, 30, 400, 410, 420, 430, 440]);
        assert_eq!(by(SortBy::Name)[..3], [420, 440, 410]);
    }

    #[test]
    fn filter_matches_name_command_user_and_pid() {
        let p = sample();
        let f = |text| order(&p, &lines(&p, text, SortBy::Pid, false));
        assert_eq!(f("RUST"), [430]);
        assert_eq!(f("usr/bin/k"), [2, 30, 400]);
        assert_eq!(f("root kw"), [30]);
        assert_eq!(f("44"), [440]);
        assert_eq!(f("  "), [1, 2, 30, 400, 410, 420, 430, 440]);
        assert!(f("nothing").is_empty());
    }

    #[test]
    fn tree_nests_children_sorted_and_keeps_ancestors_of_matches() {
        let p = sample();
        let ls = lines(&p, "", SortBy::Cpu, true);
        let rows: Vec<String> = ls
            .iter()
            .map(|l| format!("{}{}", l.prefix, p[l.at].name))
            .collect();
        assert_eq!(
            rows,
            [
                "systemd",
                "├─firefox",
                "└─kitty",
                "  └─fish",
                "    └─cargo",
                "      └─rustc",
                "kthreadd",
                "└─kworker/0:1",
            ]
        );
        let ls = lines(&p, "rustc", SortBy::Cpu, true);
        assert_eq!(order(&p, &ls), [1, 400, 410, 420, 430]);
    }

    #[test]
    fn tree_survives_a_loop() {
        let p = vec![proc(5, 6, "a", 0.0, 0), proc(6, 5, "b", 0.0, 0)];
        assert_eq!(order(&p, &lines(&p, "", SortBy::Pid, true)), [5, 6]);
    }

    fn cols(width: u16, tree: bool) -> Vec<Col> {
        layout(width, 5, 8, tree)
            .into_iter()
            .map(|(c, _)| c)
            .collect()
    }

    #[test]
    fn columns_drop_least_important_first() {
        use Col::*;
        let all = [Pid, Name, Cmd, Threads, User, Mem, Cpu, Bar];
        assert_eq!(cols(80, false), all);
        let wide = layout(80, 5, 8, false);
        assert_eq!(
            wide.iter().map(|c| c.1).sum::<u16>() + 7,
            80,
            "fills the width"
        );
        assert_eq!(cols(60, false), [Pid, Name, Cmd, User, Mem, Cpu, Bar]);
        assert_eq!(cols(52, false), [Pid, Name, User, Mem, Cpu, Bar]);
        assert_eq!(cols(44, false), [Pid, Name, User, Mem, Cpu]);
        assert_eq!(cols(36, false), [Pid, Name, Mem, Cpu]);
        assert_eq!(cols(27, false), [Name, Mem, Cpu]);
        let narrow = layout(20, 5, 8, false);
        assert_eq!(narrow, [(Name, 8), (Mem, 5), (Cpu, 5)], "the name narrows");
        assert_eq!(cols(80, true), [Pid, Name, Threads, User, Mem, Cpu, Bar]);
        assert!(
            layout(80, 5, 8, true)[1].1 > 15,
            "a tree's names take the room"
        );
        assert_eq!(cols(11, false), [Mem, Cpu]);
    }

    #[test]
    fn long_user_names_take_spare_room() {
        let user = |width, user_w, tree| {
            let l = layout(width, 5, user_w, tree);
            assert_eq!(
                l.iter().map(|c| c.1).sum::<u16>() + l.len() as u16 - 1,
                width
            );
            l.into_iter().find(|c| c.0 == Col::User).unwrap().1
        };
        assert_eq!(user(80, 8, false), 8);
        assert_eq!(user(80, 11, false), 11);
        assert_eq!(user(80, 11, true), 11);
        assert_eq!(user(44, 11, false), 10, "only what is left over");
        let mut p = sample();
        assert_eq!(user_width(&p), 8);
        p[0].user = "elevenchars".into();
        assert_eq!(user_width(&p), 11);
        p[0].user = "a-very-long-user-name".into();
        assert_eq!(user_width(&p), 12);
    }

    #[test]
    fn numbers_fit_five_cells() {
        assert_eq!(cpu_text(0.0), "0.0");
        assert_eq!(cpu_text(12.34), "12.3");
        assert_eq!(cpu_text(99.96), "100");
        assert_eq!(mem_text(0), "0");
        assert_eq!(mem_text(512 << 10), "512K");
        assert_eq!(mem_text(900 << 20), "900M");
        assert_eq!(mem_text(3 << 29), "1.5G");
        assert_eq!(mem_text(89 << 30), "89G");
        assert_eq!(pid_width(&sample()), 3);
        assert_eq!(pid_width(&[proc(4194304, 1, "x", 0.0, 0)]), 7);
    }
}
