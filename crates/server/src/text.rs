// SPDX-License-Identifier: GPL-3.0-or-later
//! Splits streamed LLM text into speakable sentences.

const MIN_LEN: usize = 12;

#[derive(Default)]
pub struct Sentences {
    buf: String,
}

impl Sentences {
    /// Appends a delta and returns any sentences it completed.
    pub fn push(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut out = Vec::new();
        while let Some(end) = self.boundary() {
            let rest = self.buf.split_off(end);
            out.push(std::mem::replace(&mut self.buf, rest).trim().to_string());
        }
        out
    }

    pub fn flush(&mut self) -> Option<String> {
        let s = std::mem::take(&mut self.buf).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    fn boundary(&self) -> Option<usize> {
        let mut chars = self.buf.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let next_ws = chars.peek().is_some_and(|(_, n)| n.is_whitespace());
            if (c == '\n' || (matches!(c, '.' | '!' | '?' | ';' | ':') && next_ws)) && i + 1 >= MIN_LEN {
                return Some(i + c.len_utf8());
            }
        }
        None
    }
}

/// Strips markdown and symbols a voice should not read out.
pub fn speakable(s: &str) -> String {
    s.lines()
        .map(|l| l.trim_start_matches(|c: char| c == '#' || c == '>' || c == '-' || c.is_whitespace()))
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['*', '`', '_', '|'], "")
        .trim()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_streamed_text() {
        let mut s = Sentences::default();
        let mut got = Vec::new();
        for d in ["Hi. It is 3.5 degrees", " today! Want", " more?", " Sure"] {
            got.extend(s.push(d));
        }
        got.extend(s.flush());
        assert_eq!(got, ["Hi. It is 3.5 degrees today!", "Want more? Sure"]);
    }

    #[test]
    fn strips_markdown() {
        assert_eq!(speakable("## Title\n- **bold** `code`"), "Title bold code");
    }
}
