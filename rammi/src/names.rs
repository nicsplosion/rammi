//! What each panel is called where a user reads it: by what it shows (`music`), not by its
//! program (`omr`). The `rammi` command takes the same names.

/// Each program's name for users. systm's boxes are named by the box (`systm-cpu`: `cpu`).
pub const PURPOSES: &[(&str, &str)] = &[
    ("timi", "clock"),
    ("vedr", "weather"),
    ("omr", "music"),
    ("fregn", "news"),
    ("stok", "stocks"),
    ("verk", "todo"),
    ("timr", "timer"),
    ("proc", "procs"),
    ("kvik", "view"),
    ("blad", "notes"),
];

/// The name users read for `program` (`omr`, or a systm box as `systm-cpu`); a program
/// without one keeps its own.
pub fn purpose(program: &str) -> &str {
    if let Some(b) = program.strip_prefix("systm-") {
        return b;
    }
    (PURPOSES.iter().find(|(p, _)| *p == program)).map_or(program, |(_, name)| name)
}

/// The program behind a name users read, as `purpose` takes it; `None` for a name that is
/// no panel's.
pub fn program(purpose: &str) -> Option<&'static str> {
    (PURPOSES.iter().find(|(_, name)| *name == purpose)).map(|(p, _)| *p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_named_by_what_they_show() {
        assert_eq!(purpose("omr"), "music");
        assert_eq!(purpose("systm-cpu"), "cpu");
        assert_eq!(purpose("editor"), "editor");
        assert_eq!(program("clock"), Some("timi"));
        assert_eq!(program("cpu"), None);
    }
}
