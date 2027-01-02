//! What a command printed, in bounded space: the start, which says what it is about, and the
//! end, which has the last error. What is left out between them is counted and told.

use std::collections::VecDeque;

/// Bytes of the start, and again of the end. About a thousand lines each.
const HALF: usize = 96 * 1024;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    start: Vec<String>,
    end: VecDeque<String>,
    /// Bytes in `start` and in `end`.
    bytes: [usize; 2],
    left_out: usize,
}

impl Kept {
    pub fn push(&mut self, line: String) {
        let size = line.len() + 1;
        if self.end.is_empty() && self.bytes[0] + size <= HALF {
            self.bytes[0] += size;
            self.start.push(line);
            return;
        }
        self.bytes[1] += size;
        self.end.push_back(line);
        // The last line always stays.
        while self.bytes[1] > HALF && self.end.len() > 1 {
            if let Some(line) = self.end.pop_front() {
                self.bytes[1] -= line.len() + 1;
                self.left_out += 1;
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.start
            .iter()
            .chain(&self.end)
            .all(|l| l.trim().is_empty())
    }

    /// Lines that are gone.
    pub fn left_out(&self) -> usize {
        self.left_out
    }

    pub fn text(&self) -> String {
        let mut text = self.start.join("\n");
        if self.left_out > 0 {
            let gone = crate::ui::count(self.left_out, "line");
            text.push_str(&format!("\n\n\u{2026} {gone} not shown \u{2026}\n"));
        }
        for line in &self.end {
            text.push('\n');
            text.push_str(line);
        }
        text.trim_matches('\n').trim_end().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_and_the_end_stay_and_the_gap_is_told() {
        let mut kept = Kept::default();
        assert!(kept.is_empty());
        for at in 0..3 {
            kept.push(format!("line {at}"));
        }
        assert_eq!(
            (kept.text().as_str(), kept.left_out()),
            ("line 0\nline 1\nline 2", 0)
        );
        for at in 3..100_000 {
            kept.push(format!("line {at}"));
        }
        let text = kept.text();
        assert!(text.starts_with("line 0\n") && text.ends_with("\nline 99999"));
        assert!(text.contains(&format!(
            "\u{2026} {} lines not shown \u{2026}",
            kept.left_out()
        )));
        assert!(text.len() < 3 * HALF);
        assert_eq!(
            text.lines().filter(|l| l.starts_with("line ")).count() + kept.left_out(),
            100_000
        );
        // One line that is longer than everything else may be.
        kept.push("x".repeat(2 * HALF));
        assert!(kept.text().ends_with('x'));
    }
}
