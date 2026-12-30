//! Bounded searches over the same character positions as page_search.
use super::{TextBlock, TextMatch, match_of, units_of};
use crate::base::deadline;
use std::net::IpAddr;

#[derive(Debug)]
enum Rule {
    Email,
    Phone,
    Card,
    Ip,
    Mask(Vec<char>),
}

/// A validated set of detectors, reusable across pages.
#[derive(Debug)]
pub struct Patterns(Vec<(String, Rule)>);

impl Patterns {
    /// A mask is a named literal with '#' for one ASCII digit and '?' for one ASCII letter.
    pub fn new(names: &[String]) -> Result<Self, &'static str> {
        if !(1..=32).contains(&names.len()) {
            return Err("Choose between 1 and 32 patterns");
        }
        let mut rules = Vec::new();
        for name in names {
            let (kind, rule) = match name.as_str() {
                "email" => ("email", Rule::Email),
                "phone" => ("phone", Rule::Phone),
                "credit_card" => ("credit_card", Rule::Card),
                "ip" => ("ip", Rule::Ip),
                _ => {
                    let Some((kind, mask)) = name.split_once('=') else {
                        return Err("Expected email, phone, credit_card, ip or name=mask");
                    };
                    if !(1..=32).contains(&kind.len())
                        || !kind.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                        || matches!(kind, "ip" | "email" | "phone" | "credit_card")
                        || mask.is_empty()
                        || mask.len() > 128
                        || mask.chars().any(char::is_control)
                    {
                        return Err("Invalid custom pattern name or mask");
                    }
                    (kind, Rule::Mask(mask.chars().collect()))
                }
            };
            if rules.iter().any(|(k, _)| k == kind) {
                return Err("Duplicate pattern name");
            }
            rules.push((kind.to_owned(), rule));
        }
        Ok(Self(rules))
    }

    /// Return candidates in reading order. Never silently truncate results.
    pub fn find(
        &self,
        blocks: &[TextBlock],
        limit: usize,
    ) -> Result<Vec<(String, TextMatch)>, &'static str> {
        let mut found = Vec::new();
        for block in blocks {
            let units = units_of(block, '\n');
            let chars: Vec<_> = units.iter().map(|u| u.original).collect();
            self.scan(&chars, |kind, start, end| {
                if found.len() >= limit {
                    return Err("Too many sensitive matches");
                }
                found.push((kind.to_owned(), match_of(&units[start..end])));
                Ok(())
            })?;
        }
        Ok(found)
    }

    /// Inspect a decoded document property without returning its sensitive text.
    pub fn matching_kinds(&self, value: &str) -> Result<Vec<String>, &'static str> {
        if value.len() > 4 * 1024 * 1024 {
            return Err("Property too large to scan");
        }
        let chars: Vec<_> = value.chars().collect();
        let mut kinds = Vec::new();
        self.scan(&chars, |kind, _, _| {
            if !kinds.iter().any(|k| k == kind) {
                kinds.push(kind.to_owned());
            }
            Ok(())
        })?;
        Ok(kinds)
    }

    fn scan(
        &self,
        chars: &[char],
        mut emit: impl FnMut(&str, usize, usize) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let mut ends = vec![0; self.0.len()];
        for (i, &c) in chars.iter().enumerate() {
            if i % 512 == 0 {
                deadline::check();
            }
            let prev = i.checked_sub(1).map(|j| chars[j]);
            if c.is_alphanumeric() && prev.is_some_and(char::is_alphanumeric) {
                continue;
            }
            let continuation =
                i >= 2 && matches!(chars[i - 1], ' ' | '-') && chars[i - 2].is_ascii_digit();
            for ((kind, rule), end) in self.0.iter().zip(&mut ends) {
                if i < *end {
                    continue;
                }
                let tail = &chars[i..];
                let len = match rule {
                    Rule::Email if !prev.is_some_and(local) => email(tail),
                    Rule::Ip => ip(tail),
                    Rule::Card if !continuation => number(tail, true),
                    Rule::Phone if !continuation || c == '+' => {
                        // A card can have several spaces between groups. Skip
                        // its full span even when only phones were requested.
                        if let Some(len) = number(tail, true) {
                            *end = i + len;
                            continue;
                        }
                        number(tail, false)
                    }
                    Rule::Mask(mask)
                        if tail.len() >= mask.len()
                            && mask.iter().zip(tail).all(|(&m, &v)| match m {
                                '#' => v.is_ascii_digit(),
                                '?' => v.is_ascii_alphabetic(),
                                _ => m == v,
                            }) =>
                    {
                        Some(mask.len())
                    }
                    _ => None,
                };
                if let Some(n) = len {
                    if tail[n - 1].is_alphanumeric()
                        && tail.get(n).is_some_and(|v| v.is_alphanumeric())
                    {
                        continue;
                    }
                    *end = i + n;
                    emit(kind, i, *end)?;
                }
            }
        }
        Ok(())
    }
}

fn local(c: char) -> bool {
    c.is_ascii_alphanumeric() || ".!#$%&'*+/=?^_`{|}~-".contains(c)
}

fn email(s: &[char]) -> Option<usize> {
    if !local(s[0]) || s[0] == '.' {
        return None;
    }
    let at = s.iter().take(65).position(|&c| !local(c))?;
    if s[at] != '@' || s[at - 1] == '.' || s[..at].windows(2).any(|w| w == ['.', '.']) {
        return None;
    }
    let mut n = at
        + 1
        + s[at + 1..]
            .iter()
            .take(255)
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
            .count();
    while s[n - 1] == '.' {
        n -= 1;
    }
    if n > 254 || n <= at + 1 {
        return None;
    }
    let domain = &s[at + 1..n];
    let dot = domain.iter().rposition(|&c| c == '.')?;
    if domain.len() - dot < 3 || !domain[dot + 1..].iter().all(char::is_ascii_alphabetic) {
        return None;
    }
    domain
        .split(|&c| c == '.')
        .all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label[0] != '-'
                && label[label.len() - 1] != '-'
        })
        .then_some(n)
}

fn ip(s: &[char]) -> Option<usize> {
    if !s[0].is_ascii_hexdigit() && s[0] != ':' {
        return None;
    }
    let mut n = s
        .iter()
        .take(46)
        .take_while(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'))
        .count();
    // A colon after a dotted IPv4 host separates the port. A colon
    // before the first dot belongs to IPv6, including mapped addresses.
    if let Some(colon) = s[..n].iter().position(|&c| c == ':')
        && s[..colon].contains(&'.')
    {
        n = colon;
    }
    while s[n - 1] == '.' {
        n -= 1;
    }
    if n > 45 || !s[..n].contains(&'.') && !s[..n].contains(&':') {
        return None;
    }
    s[..n]
        .iter()
        .collect::<String>()
        .parse::<IpAddr>()
        .ok()
        .map(|_| n)
}

fn number(s: &[char], card: bool) -> Option<usize> {
    if !s[0].is_ascii_digit() && (card || !matches!(s[0], '+' | '(')) {
        return None;
    }
    let mut digits = [0u32; 19];
    let (mut count, mut last) = (0, 0);
    for (i, &c) in s.iter().take(48).enumerate() {
        if let Some(d) = c.to_digit(10) {
            if count == 19 {
                return None;
            }
            digits[count] = d;
            count += 1;
            last = i + 1;
        } else if !(matches!(c, ' ' | '-')
            || !card && (matches!(c, '(' | ')') || i == 0 && c == '+'))
        {
            break;
        }
    }
    if card {
        if count < 13 || digits[..count].iter().all(|d| *d == digits[0]) {
            return None;
        }
        let sum: u32 = digits[..count]
            .iter()
            .rev()
            .enumerate()
            .map(|(i, &d)| {
                if i % 2 == 0 {
                    d
                } else if d > 4 {
                    2 * d - 9
                } else {
                    2 * d
                }
            })
            .sum();
        sum.is_multiple_of(10).then_some(last)
    } else {
        let range = if s[0] == '+' { 8..=15 } else { 10..=12 };
        range.contains(&count).then_some(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn card_groups_do_not_become_phones_when_scanning_properties() {
        let phones = Patterns::new(&["phone".into()]).unwrap();
        let text = "4111  1111  1111  1111";
        assert!(phones.matching_kinds(text).unwrap().is_empty());
        let both = Patterns::new(&["credit_card".into(), "phone".into()]).unwrap();
        assert_eq!(
            both.matching_kinds(&format!("{text}, +57 300 123 4567"))
                .unwrap(),
            ["credit_card", "phone"]
        );
    }

    #[test]
    fn candidates_and_boundaries() {
        let chars = |s: &str| s.chars().collect::<Vec<_>>();
        for s in [
            "a..b@example.org",
            "a@-domain.com",
            "a@localhost",
            "a@b.x",
            "a.@test.dev",
        ] {
            assert_eq!(email(&chars(s)), None);
        }
        assert_eq!(email(&chars("a+b@x.co.")), Some(8));
        for s in ["127.0.0.1", "2001:db8::1", "::1"] {
            assert_eq!(ip(&chars(s)), Some(s.len()));
        }
        assert_eq!(ip(&chars("999.0.0.1")), None);
        for (input, address) in [
            ("192.0.2.1:443/demo", "192.0.2.1"),
            ("192.0.2.1...", "192.0.2.1"),
            ("::ffff:192.0.2.1", "::ffff:192.0.2.1"),
            ("2001:db8::1...", "2001:db8::1"),
        ] {
            assert_eq!(ip(&chars(input)), Some(address.len()));
        }
        assert_eq!(ip(&chars("999.0.0.1:443")), None);
        assert_eq!(email(&chars("a+b@x.co...")), Some(8));
        assert_eq!(number(&chars("4111 1111 1111 1111"), true), Some(19));
        for s in [
            "0000000000000000",
            "4111111111111112",
            "41111111111111111111",
        ] {
            assert_eq!(number(&chars(s), true), None);
        }
        assert_eq!(number(&chars("+57 300 123 4567"), false), Some(16));
        assert_eq!(number(&chars("2026-12-22"), false), None);
    }
}
