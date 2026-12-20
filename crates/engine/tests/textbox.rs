//! Breaking a text into lines for a box.

use ozaru_engine::base::{Error, ErrorKind};
use ozaru_engine::writer::{Align, wrap};

// Every character is one unit wide.
fn lines(text: &str, width: f64) -> Vec<String> {
    wrap(text, width, &mut |s| Ok(s.chars().count() as f64))
        .unwrap()
        .iter()
        .map(|l| l.text())
        .collect()
}

#[test]
fn words_go_on_a_line_while_they_fit() {
    assert_eq!(
        lines("one two three four", 9.0),
        ["one two", "three", "four"]
    );
    assert_eq!(lines("one two three four", 13.0), ["one two three", "four"]);
    assert_eq!(lines("one two", 7.0), ["one two"]);
}

#[test]
fn new_lines_start_paragraphs_and_empty_ones_stay() {
    assert_eq!(lines("a\n\nb", 10.0), ["a", "", "b"]);
    assert_eq!(lines("a\r\nb\rc", 10.0), ["a", "b", "c"]);
    assert_eq!(lines("", 10.0), [""]);
}

#[test]
fn runs_of_spaces_count_as_one() {
    assert_eq!(lines("  a \t  b  ", 10.0), ["a b"]);
}

#[test]
fn a_word_wider_than_the_box_breaks_between_characters() {
    assert_eq!(lines("abcdefghij", 4.0), ["abcd", "efgh", "ij"]);
    assert_eq!(lines("x abcdefghij y", 4.0), ["x", "abcd", "efgh", "ij y"]);
    // Even a box narrower than a character gets one character a line.
    assert_eq!(lines("abc", 0.5), ["a", "b", "c"]);
}

#[test]
fn the_width_and_the_end_of_paragraphs_are_kept() {
    let lines = wrap("aa bb cc\ndd", 5.0, &mut |s| Ok(s.chars().count() as f64)).unwrap();
    let widths: Vec<_> = lines.iter().map(|l| l.width).collect();
    let ends: Vec<_> = lines.iter().map(|l| l.ends_paragraph).collect();
    assert_eq!(widths, [5.0, 2.0, 2.0]);
    assert_eq!(ends, [false, true, true]);
}

#[test]
fn alignment_gives_where_a_line_starts_and_how_it_stretches() {
    let lines = wrap("aa bb cc dd", 8.0, &mut |s| Ok(s.chars().count() as f64)).unwrap();
    let first = &lines[0];
    assert_eq!(first.text(), "aa bb cc");
    assert_eq!(first.start(Align::Left, 10.0), 0.0);
    assert_eq!(first.start(Align::Center, 10.0), 1.0);
    assert_eq!(first.start(Align::Right, 10.0), 2.0);
    assert_eq!(first.start(Align::Justify, 10.0), 0.0);
    assert_eq!(first.extra_gap(10.0), 1.0);
    // The last line of a paragraph, and one of a single word, aren't stretched.
    assert_eq!(lines[1].extra_gap(10.0), 0.0);
    let single = wrap("abcd efgh", 5.0, &mut |s| Ok(s.chars().count() as f64)).unwrap();
    assert_eq!(single[0].extra_gap(10.0), 0.0);
}

#[test]
fn an_error_of_the_measure_is_passed_on() {
    let result = wrap("a b", 5.0, &mut |_| {
        Err(Error::new(ErrorKind::UnsupportedCharacter, 0))
    });
    assert_eq!(result.unwrap_err().kind(), ErrorKind::UnsupportedCharacter);
}

// ---------------------------------------------------------------------------
// Rich text

mod rich {
    use ozaru_engine::writer::{Align, RichLine, wrap_rich};

    // Every character is one unit wide, two in style 1.
    fn lines(runs: &[(&str, usize)], width: f64) -> Vec<RichLine> {
        let runs: Vec<(String, usize)> = runs.iter().map(|(t, s)| (t.to_string(), *s)).collect();
        wrap_rich(&runs, width, &mut |style, s| {
            Ok(s.chars().count() as f64 * if style == 1 { 2.0 } else { 1.0 })
        })
        .unwrap()
    }

    fn texts(lines: &[RichLine]) -> Vec<String> {
        lines.iter().map(RichLine::text).collect()
    }

    #[test]
    fn lines_break_over_the_runs() {
        // "two" is two wide per letter in style 1: 6.
        let found = lines(&[("one ", 0), ("two", 1), (" three four", 0)], 10.0);
        assert_eq!(texts(&found), ["one two", "three four"]);
        assert_eq!(found[0].width, 10.0);
        assert!(found.iter().all(|l| l.width <= 10.0));
    }

    #[test]
    fn a_word_that_changes_style_stays_whole() {
        let found = lines(&[("ab", 0), ("cd", 1), (" e", 0)], 8.0);
        assert_eq!(texts(&found), ["abcd e"]);
        let found = lines(&[("x ab", 0), ("cd", 1), (" e", 0)], 8.0);
        assert_eq!(texts(&found), ["x abcd", "e"]);
        let styles: Vec<usize> = found[0].items.iter().map(|i| i.style).collect();
        assert_eq!(styles, [0, 0, 0, 1]);
    }

    #[test]
    fn new_lines_end_paragraphs_and_spaces_collapse() {
        let found = lines(&[("a  b\n\n  c", 0)], 10.0);
        assert_eq!(texts(&found), ["a b", "", "c"]);
        assert!(found.iter().all(|l| l.ends_paragraph));
        assert!(lines(&[], 10.0).is_empty());
        assert_eq!(texts(&lines(&[("a\r\nb", 0)], 10.0)), ["a", "b"]);
    }

    #[test]
    fn a_word_wider_than_the_box_breaks_between_letters() {
        let found = lines(&[("ab", 0), ("cdef", 1), ("g", 0)], 5.0);
        assert_eq!(texts(&found), ["abc", "de", "fg"]);
        assert!(found.iter().all(|l| l.width <= 5.0));
    }

    #[test]
    fn lines_start_and_stretch_like_plain_ones() {
        let found = lines(&[("ab cd ef", 0)], 20.0);
        let line = &found[0];
        assert_eq!(line.width, 8.0);
        assert_eq!(line.start(Align::Left, 20.0), 0.0);
        assert_eq!(line.start(Align::Center, 20.0), 6.0);
        assert_eq!(line.start(Align::Right, 20.0), 12.0);
        // The last line of a paragraph is not stretched.
        assert_eq!(line.extra_gap(20.0), 0.0);
        let found = lines(&[("ab cd ef", 0)], 6.0);
        assert_eq!(texts(&found), ["ab cd", "ef"]);
        assert_eq!(found[0].extra_gap(6.0), 1.0);
        let found = lines(&[("ab cd ef", 0)], 7.0);
        assert!(!found[0].ends_paragraph);
        assert_eq!(found[0].extra_gap(7.0), 2.0);
    }
}
