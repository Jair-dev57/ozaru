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
