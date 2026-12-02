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

/// First non-empty line, without emojis or surrounding quotes, e.g. for an idle thought.
pub fn one_line(s: &str) -> Option<String> {
    let emoji = |c: char| c >= '\u{1F000}' || ('\u{2600}'..='\u{27BF}').contains(&c) || matches!(c, '\u{200D}' | '\u{FE00}'..='\u{FE0F}');
    let line = s.lines().map(|l| l.chars().filter(|&c| !emoji(c)).collect::<String>()).find(|l| !l.trim().is_empty())?;
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let line = line.trim_matches(|c| matches!(c, '"' | '“' | '”' | '*' | ' '));
    (!line.is_empty()).then(|| line.to_string())
}

/// Whether `reply` ends with a question, ignoring closing quotes, markdown and emojis.
pub fn asks(reply: &str) -> bool {
    reply.trim_end_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '.' | '!' | '?')).ends_with('?')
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

    #[test]
    fn detects_questions() {
        assert!(asks("Sure. Which city?"));
        assert!(asks("**Which city?** 🌍\n"));
        assert!(!asks("Which city? Tell me any time."));
        assert!(!asks("It is sunny."));
        assert!(!asks(""));
    }

    #[test]
    fn one_line_thought() {
        assert_eq!(one_line("\n\"Tunnels under Paris? 🕵️\u{200D}♂️\"\nmore").as_deref(), Some("Tunnels under Paris?"));
        assert_eq!(one_line(" 🌧️ \n"), None);
    }
}
