// SPDX-License-Identifier: GPL-3.0-only
//! On-screen keyboard text, as edits.
//!
//! Neither X11 windows nor egui expose their text to Android, so the keyboard is told about an
//! imaginary field with one space on each side of the cursor (the technique of Termux:X11).
//! Composed words are typed at once and corrected with backspaces.

/// What to do with the focused field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Remove characters before the cursor, then type.
    Type {
        back: usize,
        text: String,
    },
    Enter,
    DeleteForward,
    Left,
    Right,
}

#[derive(Debug)]
pub struct Ime {
    composing: String,
    batch: i32,
    /// Cursor position in the imaginary field, as told to the keyboard.
    cursor: i32,
    requested: Option<i32>,
    reset_cursor: bool,
}

impl Default for Ime {
    fn default() -> Self {
        Self {
            composing: String::new(),
            batch: 0,
            cursor: 1,
            requested: None,
            reset_cursor: false,
        }
    }
}

/// Selections to report to the keyboard, in order.
pub type Report = Vec<i32>;

impl Ime {
    pub fn begin_batch(&mut self) {
        self.batch += 1;
        if self.batch == 1 {
            self.reset_cursor = false;
            self.requested = None;
        }
    }

    /// Returns whether a batch is still open.
    pub fn end_batch(&mut self) -> (bool, Report) {
        if self.batch == 0 {
            return (false, vec![]);
        }
        self.batch -= 1;
        if self.batch > 0 {
            return (true, vec![]);
        }
        self.requested = None;
        (false, self.report())
    }

    fn report(&mut self) -> Report {
        if self.reset_cursor {
            self.cursor = 1;
            return vec![-1, 1];
        }
        vec![self.cursor]
    }

    fn replace(&mut self, text: &str) -> Edit {
        let common: usize = self
            .composing
            .chars()
            .zip(text.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum();
        Edit::Type {
            back: self.composing[common..].chars().count(),
            text: text[common..].to_owned(),
        }
    }

    pub fn compose(&mut self, text: &str) -> Edit {
        let edit = self.replace(text);
        self.composing = text.to_owned();
        edit
    }

    pub fn commit(&mut self, text: &str, new_cursor: i32) -> (Edit, Report) {
        if text == "\n" || text == "\r\n" {
            // Some keyboards commit a line break instead of using the action key.
            self.composing.clear();
            return (Edit::Enter, vec![]);
        }
        if new_cursor > 0 {
            self.cursor =
                (new_cursor - 1 + self.cursor + text.encode_utf16().count() as i32).max(1);
        } else {
            self.reset_cursor = true;
        }
        let report = if self.batch == 0 {
            self.report()
        } else {
            vec![]
        };
        let edit = self.replace(text);
        self.composing.clear();
        (edit, report)
    }

    pub fn finish_composing(&mut self) {
        self.composing.clear();
    }

    pub fn delete(&mut self, before: i32, after: i32) -> Vec<Edit> {
        let (before, after) = (before.max(0), after.max(0));
        if before > 0 && self.requested.is_some_and(|r| r > self.cursor) {
            // Gboard tidies up the space after the cursor, which does not really exist.
            self.requested = self.requested.map(|r| r - before);
            return vec![];
        }
        self.cursor -= before;
        self.reset_cursor |= self.cursor <= 1;
        // The deleted characters may be part of the word being composed.
        for _ in 0..before {
            self.composing.pop();
        }
        let mut out = vec![];
        if before > 0 {
            out.push(Edit::Type {
                back: before as usize,
                text: String::new(),
            });
        }
        out.extend((0..after).map(|_| Edit::DeleteForward));
        out
    }

    /// Dragging on the space bar moves the cursor.
    pub fn select(&mut self, start: i32, end: i32) -> (Option<Edit>, Report) {
        if self.batch > 0 {
            if start == end && start > self.cursor {
                self.requested = Some(start);
            }
            return (None, vec![]);
        }
        let edit = match (start == end, start) {
            (true, s) if s < 1 => Some(Edit::Left),
            (true, s) if s > 1 => Some(Edit::Right),
            _ => None,
        };
        self.cursor = 1;
        (edit, vec![-1, 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ty(back: usize, text: &str) -> Edit {
        Edit::Type {
            back,
            text: text.into(),
        }
    }

    /// Applies edits to a real text field with the cursor at the end.
    fn apply(field: &mut String, e: &Edit) {
        if let Edit::Type { back, text } = e {
            for _ in 0..*back {
                field.pop();
            }
            field.push_str(text);
        }
    }

    #[test]
    fn composing_types_only_the_difference() {
        let mut i = Ime::default();
        assert_eq!(i.compose("h"), ty(0, "h"));
        assert_eq!(i.compose("he"), ty(0, "e"));
        assert_eq!(i.compose("hel"), ty(0, "l"));
        assert_eq!(i.compose("he"), ty(1, ""));
        assert_eq!(i.commit("Hello", 1).0, ty(2, "Hello"));
        assert_eq!(i.commit(" ", 1).0, ty(0, " "), "a new word starts clean");
    }

    #[test]
    fn devanagari_and_emoji_count_as_characters() {
        let (mut i, mut field) = (Ime::default(), String::from("क "));
        for text in ["न", "नम", "नमस्ते", "नमस्त", "🙂"] {
            let e = i.compose(text);
            apply(&mut field, &e);
            assert_eq!(field, format!("क {text}"));
        }
    }

    #[test]
    fn enter_and_cursor_reports() {
        let mut i = Ime::default();
        assert_eq!(i.commit("\n", 1), (Edit::Enter, vec![]));
        assert_eq!(i.commit("ab", 1).1, [3]);
        i.begin_batch();
        i.begin_batch();
        assert_eq!(i.commit("c", 1).1, [0; 0]);
        assert_eq!(i.end_batch(), (true, vec![]));
        assert_eq!(i.end_batch(), (false, vec![4]));
        assert_eq!(
            i.end_batch(),
            (false, vec![]),
            "extra calls after a reset do no harm"
        );
    }

    #[test]
    fn deleting() {
        let mut i = Ime::default();
        i.commit("abc", 1);
        assert_eq!(i.delete(2, 1), [ty(2, ""), Edit::DeleteForward]);
        assert!(i.delete(-1, -1).is_empty());
        // Gboard selects past the imaginary space and deletes it.
        i.begin_batch();
        i.select(5, 5);
        assert!(i.delete(1, 0).is_empty());
        i.end_batch();
        assert_eq!(i.delete(1, 0), [ty(1, "")]);
        let mut i = Ime::default();
        i.compose("cat");
        i.delete(1, 0);
        assert_eq!(i.compose("car"), ty(0, "r"));
    }

    #[test]
    fn space_bar_cursor_control() {
        let mut i = Ime::default();
        assert_eq!(i.select(0, 0), (Some(Edit::Left), vec![-1, 1]));
        assert_eq!(i.select(2, 2), (Some(Edit::Right), vec![-1, 1]));
        assert_eq!(i.select(0, 2).0, None);
    }
}
