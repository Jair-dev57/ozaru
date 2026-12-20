#![no_main]

use libfuzzer_sys::fuzz_target;
use ozaru_engine::writer::{Align, wrap, wrap_rich};

// Breaks the input text to a width taken from its first bytes, with each
// character as wide as its code point allows. No line is wider than the box
// unless it is a single character, the words of the lines are the words of the
// text in order, and it never panics or loops.
fuzz_target!(|data: &[u8]| {
    let [a, b, rest @ ..] = data else { return };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let width = f64::from(u16::from_le_bytes([*a, *b])) / 64.0;
    let mut measure = |s: &str| {
        Ok(s.chars()
            .map(|c| 1.0 + f64::from(u32::from(c) % 7))
            .sum::<f64>())
    };
    let Ok(lines) = wrap(text, width, &mut measure) else {
        return;
    };
    let mut joined = Vec::new();
    for line in &lines {
        assert!(line.width <= width + 1e-6 || line.text().chars().count() == 1);
        for align in [Align::Left, Align::Center, Align::Right, Align::Justify] {
            assert!(line.start(align, width.max(line.width)) >= -1e-6);
        }
        assert!(line.extra_gap(width.max(line.width)) >= 0.0);
        joined.extend(line.words.iter().flat_map(|w| w.chars()));
    }
    let expected: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    // `\r`, `\n` and tabs split; other white space stays in a word, so only
    // compare when the text has none of it.
    if !text.chars().any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n' | '\r')) {
        assert_eq!(joined, expected);
    }

    // The same text as rich text in runs of three characters in two styles:
    // the lines hold the same letters in order, and none is wider than the box
    // unless it is one character.
    let chars: Vec<char> = text.chars().collect();
    let runs: Vec<(String, usize)> = chars
        .chunks(3)
        .enumerate()
        .map(|(i, chunk)| (chunk.iter().collect(), i % 2))
        .collect();
    let mut rich_measure = |style: usize, s: &str| {
        Ok(s.chars()
            .map(|c| 1.0 + f64::from(u32::from(c) % 7) + style as f64)
            .sum::<f64>())
    };
    let Ok(rich) = wrap_rich(&runs, width, &mut rich_measure) else {
        return;
    };
    let mut letters = Vec::new();
    for line in &rich {
        let sum: f64 = line.items.iter().map(|item| item.width).sum();
        assert!((sum - line.width).abs() < 1e-6);
        let count: usize = line.items.iter().map(|item| item.text.chars().count()).sum();
        assert!(line.width <= width + 1e-6 || count == 1);
        for align in [Align::Left, Align::Center, Align::Right, Align::Justify] {
            assert!(line.start(align, width.max(line.width)) >= -1e-6);
        }
        assert!(line.extra_gap(width.max(line.width)) >= 0.0);
        letters.extend(
            line.items
                .iter()
                .flat_map(|item| item.text.chars())
                .filter(|c| !c.is_whitespace()),
        );
    }
    if !text.chars().any(|c| c.is_whitespace() && !matches!(c, ' ' | '\t' | '\n' | '\r')) {
        assert_eq!(letters, expected);
    }
});
