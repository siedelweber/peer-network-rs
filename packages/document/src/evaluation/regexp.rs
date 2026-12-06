//! mod:module:regexp
//!
//! The `.regexp` seam: the only module in the crate that names the
//! regular-expression library.
//!
//! The signed exception that admits a regex engine at all is scoped to
//! this operator, not to the crate, so every other recognizer here is a
//! hand-written scanner (´[PEERNETWORK-dec:xchg:regexp-seam]´). The seam is
//! three methods wide — compile, match, and the pattern as given — and it
//! stays one file, so replacing the engine behind it is a one-file change.
//!
//! Two properties are required of whatever stands behind it: that it
//! implement the XSD flavor itself, so this crate holds a wrapper and never
//! a translator; and that compiling a pattern not execute it, so a pattern
//! this crate cannot use is refused at preparation rather than at match
//! time. The engine is `regexml` (´[PEERNETWORK-dec:xchg:regexp-engine]´), entered
//! through `Regex::xsd` and never through `Regex::xpath`, whose `XPath`
//! `fn:matches` semantics are a substring search that would accept subjects
//! `.regexp` rejects.
//!
//! # XSD divergences
//!
//! RFC 8610 §3.8.3 defines `.regexp` against the XSD flavor, which differs
//! from the Perl-descended dialect every mainstream engine implements in
//! ways that are not stylistic. The design records the divergences
//! (´[PEERNETWORK-rep:xchg:xsd-divergences]´); each is asserted against this engine's
//! actual behavior in the tests below, so the list is checked rather than
//! recited.
//!
//! - **Anchoring is implicit** at head and tail. There is no partial-match
//!   method here and never will be, and no anchoring is done to the
//!   engine's answer: running an engine unanchored and comparing the match
//!   span against the subject's length is wrong, because a leftmost-first
//!   engine returns the first alternative that matches at the leftmost
//!   position — `a|ab` against `ab` yields a match of span 0 to 1, and a
//!   span check would reject a subject XSD accepts
//!   (´[PEERNETWORK-conv:xchg:regexp-anchoring]´).
//! - **`^` and `$` are ordinary characters**, matching themselves. Because
//!   anchoring is implicit, XSD makes them metacharacters nowhere.
//! - **Character-class subtraction** `[a-z-[aeiou]]` exists.
//! - **The multi-character escapes** `\i`, `\I`, `\c`, and `\C` name the
//!   XML name-start and name characters.
//! - **Backreferences, lookaround, and lazy quantifiers are absent.** The
//!   third runs in the dangerous direction: `a*?` is not a lazy quantifier
//!   in XSD, so an engine reading it as one would accept a pattern XSD
//!   rejects. This engine refuses it.
//!
//! # The anchored matcher and the budget, by pinned fork
//!
//! The engine's own `Regex::is_match` searches — the `XPath` `fn:matches`
//! reading, under `Regex::xsd` as much as under `Regex::xpath`, because
//! the language argument selects the pattern dialect and not the matching
//! discipline. The anchored discipline this seam requires is
//! `Regex::is_full_match_bounded`, exposed by the pinned fork this crate
//! depends on (the anchored exposure is filed upstream as
//! Paligo/regexml#15; the pinned source also retains the nullable-counted
//! repetition correction (´[PEERNETWORK-amend:xchg:nullable-counted-repetition]´)).
//! [`XsdPattern::is_match`] goes through it and through nothing else, so a
//! pattern matches exactly when it accounts for the whole subject, within
//! [`OPS_BUDGET`] operations.
//!
//! # One level of string escaping
//!
//! A pattern arrives inside a CDDL text literal, and RFC 8610 §3.8.3.1 is
//! explicit that "there is one level of string escaping before the XSD
//! escaping rules are applied". What reaches [`XsdPattern::compile`] is
//! therefore the *denotation* of the literal, not its spelling: the
//! conventions' own pattern is written `\\.` in CDDL and compiled as `\.`.
//! Undoing the CDDL level belongs to the syntax tree that holds the
//! literal, not to this module.
//!
//! # Runtime characterization
//!
//! A Saxon-derived engine backtracks, so no linear-time bound in the
//! length of the subject is available by construction, and the guard duty
//! (´[PEERNETWORK-req:xchg:regexp-guard]´) is discharged by measurement. Under the
//! correct anchored matching the classic exponential shapes are real —
//! `(a+)+b` against thirty characters measured **761 seconds** unbounded
//! (2026-08-21), where the unanchored search's early-exit optimizations
//! had masked the blowup at microseconds. The remedy the guard requirement
//! pre-authorized therefore stands: every match runs under the
//! deterministic operation budget [`OPS_BUDGET`], exhaustion is a loud
//! refusal and never an answer, and [`tests::pathological_patterns`]
//! asserts the deterministic budget refusal. The exposure is
//! narrow either way, since patterns execute only out of theories a
//! reader deliberately acquired.

use std::sync::Arc;

use regexml::Regex;

use super::error::RegexpError;

#[cfg(test)]
#[path = "regexp_oracle.rs"]
mod oracle;

/// The operation budget of one [`XsdPattern::is_match`] call.
///
/// Calibrated 2026-08-21 against the pinned engine (debug build): the
/// conventions' namespace-form pattern costs 253 operations to accept a
/// 56-character label and 1017 to reject one — rejection is the expensive
/// direction — while `(a+)+b` against thirty characters exhausts any
/// budget (761 s unbounded; ×16 more operations per four characters of
/// subject). 100 000 leaves two orders of magnitude of headroom over the
/// measured legitimate cases and refuses the exponential shapes in
/// single-digit milliseconds. Raising it is a recorded decision, not a
/// tweak: the budget is part of what a verdict means.
pub(crate) const OPS_BUDGET: usize = 100_000;

/// A compiled XSD regular expression, as `.regexp` means it.
///
/// Held behind an [`Arc`] because the engine's `Regex` is not [`Clone`] and
/// a prepared theory is: it carries every pattern it compiled, and cloning
/// one must not recompile them.
#[derive(Clone, Debug)]
pub struct XsdPattern {
    source: Box<str>,
    regex: Arc<Regex>,
}

impl XsdPattern {
    /// Compile a pattern under XML Schema rules.
    ///
    /// A pattern this crate cannot use is refused here rather than at match
    /// time, which is what makes satisfaction total once a prepared theory exists.
    ///
    /// The flags argument the engine takes is always empty: XSD flags are
    /// an XPath-level notion that `.regexp` gives no syntax for, so there
    /// is nothing for a caller to pass and no parameter to pass it through.
    pub(crate) fn compile(pattern: &str) -> Result<XsdPattern, RegexpError> {
        match Regex::xsd(pattern, "") {
            Ok(regex) => Ok(XsdPattern {
                source: pattern.into(),
                regex: Arc::new(regex),
            }),
            Err(regexml::Error::Syntax(detail)) => Err(RegexpError::Malformed { detail }),
            Err(other) => Err(RegexpError::EngineRefused {
                detail: format!("{other:?}"),
            }),
        }
    }

    /// Whether the pattern matches the whole of `text`, within the
    /// operation budget.
    ///
    /// XSD regular expressions are implicitly anchored at head and tail, so
    /// there is no partial-match method here and never will be, and no
    /// anchoring is applied to the engine's answer — the engine's own
    /// anchored matcher delivers it.
    ///
    /// A backtracking engine offers no time bound, so the walk is metered:
    /// a match that does not complete within [`OPS_BUDGET`] operations is
    /// [`RegexpError::BudgetExhausted`], never a bool — refusal is loud,
    /// deterministic, and machine-independent, because the budget counts
    /// operations and not time.
    pub fn is_match(&self, text: &str) -> Result<bool, RegexpError> {
        self.regex
            .is_full_match_bounded(text, OPS_BUDGET)
            .map_err(|_| RegexpError::BudgetExhausted { budget: OPS_BUDGET })
    }

    /// The pattern as given, for diagnostics.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    /// Compile, or fail the test naming the pattern that would not compile.
    fn compile(pattern: &str) -> XsdPattern {
        match XsdPattern::compile(pattern) {
            Ok(compiled) => compiled,
            Err(error) => panic!("expected {pattern:?} to compile, but: {error}"),
        }
    }

    fn refuse(pattern: &str) -> RegexpError {
        match XsdPattern::compile(pattern) {
            Ok(_) => panic!("expected {pattern:?} to be refused, but it compiled"),
            Err(error) => error,
        }
    }

    /// Whole-string matching, the anchored discipline the seam requires: a
    /// pattern matches only when it accounts for the whole subject, so a
    /// match against a strict superstring or a substring fails. The engine's
    /// own anchored matcher delivers this (´[PEERNETWORK-dec:xchg:regexp-engine]´).
    ///
    /// The alternation case is the counterexample that rules out ever
    /// recovering anchoring from a span check: a leftmost-first engine
    /// matches `a` in `a|ab` and reports span 0..1, so a span check would
    /// reject a subject XSD accepts through the second alternative.
    ///
    /// Claim: A pattern matches only where it accounts for the whole subject, a superstring and a substring alike failing.
    /// ´claim:regexp:a-pattern-matches-the-whole-subject´
    /// ´test:unit:xsd-whole-string-matching´
    #[test]
    fn xsd_whole_string_matching() {
        let p = compile("a");
        assert!(p.is_match("a").expect("within budget"));
        assert!(!p.is_match("ab").expect("within budget"));
        assert!(!p.is_match("ba").expect("within budget"));
        assert!(!p.is_match("bab").expect("within budget"));

        let alternation = compile("a|ab");
        assert!(alternation.is_match("ab").expect("within budget"));
        assert!(!alternation.is_match("abc").expect("within budget"));

        let bounded = compile("a{2,3}");
        assert!(!bounded.is_match("aaaa").expect("within budget"));

        let three = compile(".{3}");
        assert!(!three.is_match("äöüx").expect("within budget"));

        let label = compile(r"[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+");
        assert!(!label.is_match("Com.example").expect("within budget"));
        assert!(!label.is_match("com.example ").expect("within budget"));
    }

    /// Both alternatives are reachable, which is what a span check would
    /// break even against an anchored engine.
    ///
    /// Claim: Anchoring leaves both branches of an alternation reachable, which a span check would not.
    /// ´claim:regexp:every-alternative-stays-reachable´
    /// ´test:unit:alternation-reaches-its-second-branch´
    #[test]
    fn alternation_reaches_its_second_branch() {
        let p = compile("a|ab");
        assert!(p.is_match("ab").expect("within budget"));
        assert!(p.is_match("a").expect("within budget"));
    }

    /// Claim: The anchor characters of other dialects are ordinary characters here.
    /// ´claim:regexp:the-anchor-characters-are-ordinary´
    /// ´test:unit:caret-is-an-ordinary-character´
    #[test]
    fn caret_is_an_ordinary_character() {
        let p = compile("^a");
        assert!(p.is_match("^a").expect("within budget"));
        assert!(!p.is_match("a").expect("within budget"));
    }

    /// Claim: The pattern a$ matches the literal dollar-bearing subject and refuses bare a, preserving this dialect's non-anchor semantics.
    /// (´claim:regexp:the-anchor-characters-are-ordinary´)
    /// ´test:unit:dollar-is-an-ordinary-character´
    #[test]
    fn dollar_is_an_ordinary_character() {
        let p = compile("a$");
        assert!(p.is_match("a$").expect("within budget"));
        assert!(!p.is_match("a").expect("within budget"));
    }

    /// The engine reads an escaped `$` as an error rather than as the
    /// character, which is stricter than treating `$` as ordinary and is
    /// the engine's own reading of the XSD escape table.
    ///
    /// Claim: An escape the XSD table does not name is refused rather than read as the character.
    /// ´claim:regexp:an-escape-outside-the-table-is-refused´
    /// ´test:unit:an-escaped-dollar-is-refused´
    #[test]
    fn an_escaped_dollar_is_refused() {
        assert!(matches!(refuse(r"a\$"), RegexpError::Malformed { .. }));
    }

    /// Claim: A character class subtracts the class written inside it.
    /// ´claim:regexp:a-character-class-subtracts´
    /// ´test:unit:character-classes-subtract´
    #[test]
    fn character_classes_subtract() {
        let p = compile("[a-z-[aeiou]]");
        assert!(p.is_match("b").expect("within budget"));
        assert!(p.is_match("z").expect("within budget"));
        assert!(!p.is_match("a").expect("within budget"));
        assert!(!p.is_match("u").expect("within budget"));
    }

    /// Claim: The name-start and name escapes admit the characters XML names in them.
    /// ´claim:regexp:the-xml-name-escapes-are-understood´
    /// ´test:unit:the-xml-name-start-escape-is-understood´
    #[test]
    fn the_xml_name_start_escape_is_understood() {
        let p = compile(r"\i");
        assert!(p.is_match("a").expect("within budget"));
        assert!(p.is_match("_").expect("within budget"));
        assert!(p.is_match(":").expect("within budget"));
        assert!(!p.is_match("1").expect("within budget"));
        assert!(!p.is_match("-").expect("within budget"));
    }

    /// Claim: The XML name escape admits the tested letter, dash, dot and digit but refuses space, preserving its character-class boundary.
    /// (´claim:regexp:the-xml-name-escapes-are-understood´)
    /// ´test:unit:the-xml-name-escape-is-understood´
    #[test]
    fn the_xml_name_escape_is_understood() {
        let p = compile(r"\c");
        assert!(p.is_match("a").expect("within budget"));
        assert!(p.is_match("-").expect("within budget"));
        assert!(p.is_match(".").expect("within budget"));
        assert!(p.is_match("1").expect("within budget"));
        assert!(!p.is_match(" ").expect("within budget"));
    }

    /// Claim: Each name escape has a complement admitting exactly what it refuses.
    /// ´claim:regexp:the-name-escapes-have-complements´
    /// ´test:unit:the-name-escapes-have-complements´
    #[test]
    fn the_name_escapes_have_complements() {
        let start = compile(r"\I");
        assert!(start.is_match("1").expect("within budget"));
        assert!(!start.is_match("a").expect("within budget"));

        let name = compile(r"\C");
        assert!(name.is_match(" ").expect("within budget"));
        assert!(!name.is_match("a").expect("within budget"));
    }

    /// The divergence in the dangerous direction: an engine reading `a*?`
    /// as a lazy quantifier would accept a pattern XSD rejects and match a
    /// different language. This engine rejects it.
    ///
    /// Claim: A lazy quantifier is refused rather than read as a language XSD never names.
    /// ´claim:regexp:a-lazy-quantifier-is-refused´
    /// ´test:unit:lazy-quantifiers-are-refused´
    #[test]
    fn lazy_quantifiers_are_refused() {
        assert!(matches!(refuse("a*?"), RegexpError::Malformed { .. }));
        assert!(matches!(refuse("a+?"), RegexpError::Malformed { .. }));
        assert!(matches!(refuse("a{2,3}?"), RegexpError::Malformed { .. }));
    }

    /// Claim: A backreference is refused, XSD having none.
    /// ´claim:regexp:a-backreference-is-refused´
    /// ´test:unit:backreferences-are-refused´
    #[test]
    fn backreferences_are_refused() {
        assert!(matches!(refuse(r"(a)\1"), RegexpError::Malformed { .. }));
    }

    /// Claim: Lookaround is refused, XSD having none.
    /// ´claim:regexp:lookaround-is-refused´
    /// ´test:unit:lookaround-is-refused´
    #[test]
    fn lookaround_is_refused() {
        assert!(matches!(refuse("(?=a)b"), RegexpError::Malformed { .. }));
    }

    /// Claim: A malformed pattern is refused with the engine's own account of what is wrong with it.
    /// ´claim:regexp:a-malformed-pattern-carries-an-account´
    /// ´test:unit:malformed-patterns-carry-the-engines-account´
    #[test]
    fn malformed_patterns_carry_the_engines_account() {
        for pattern in ["[a-", "(a", "a{2,1}", "*a"] {
            match XsdPattern::compile(pattern) {
                Ok(_) => panic!("expected {pattern:?} to be refused"),
                Err(RegexpError::Malformed { detail }) => {
                    assert!(!detail.is_empty(), "{pattern:?} refused with no account");
                }
                Err(other) => panic!("expected {pattern:?} malformed, got {other}"),
            }
        }
    }

    /// Claim: A bounded quantifier admits the counts between its bounds and no others.
    /// ´claim:regexp:a-bounded-quantifier-binds-both-ends´
    /// ´test:unit:quantifiers-and-bounds-behave´
    #[test]
    fn quantifiers_and_bounds_behave() {
        let p = compile("a{2,3}");
        assert!(!p.is_match("a").expect("within budget"));
        assert!(p.is_match("aa").expect("within budget"));
        assert!(p.is_match("aaa").expect("within budget"));
    }

    /// Claim: A pattern able to match nothing matches the empty subject.
    /// ´claim:regexp:a-nullable-pattern-matches-the-empty-subject´
    /// ´test:unit:the-empty-subject-matches-a-nullable-pattern´
    #[test]
    fn the_empty_subject_matches_a_nullable_pattern() {
        let p = compile("a*");
        assert!(p.is_match("").expect("within budget"));
        assert!(p.is_match("aaa").expect("within budget"));
    }

    /// Claim: A Unicode category class admits the characters of that category alone.
    /// ´claim:regexp:a-unicode-category-is-understood´
    /// ´test:unit:unicode-categories-are-understood´
    #[test]
    fn unicode_categories_are_understood() {
        let p = compile(r"\p{Lu}+");
        assert!(p.is_match("AB").expect("within budget"));
        assert!(!p.is_match("ab").expect("within budget"));
    }

    /// The engine counts characters, not bytes: three non-ASCII characters
    /// are three units to `.{3}`.
    ///
    /// Claim: The engine counts characters and not bytes, so a non-ASCII character is one unit.
    /// ´claim:regexp:the-engine-counts-characters´
    /// ´test:unit:non-ascii-subjects-match-by-character´
    #[test]
    fn non_ascii_subjects_match_by_character() {
        let p = compile(".{3}");
        assert!(p.is_match("äöü").expect("within budget"));
        assert!(!p.is_match("ä").expect("within budget"));
    }

    /// Claim: A compiled pattern reports the source it was given, character for character.
    /// ´claim:regexp:the-source-is-the-pattern-as-given´
    /// ´test:unit:the-source-is-the-pattern-as-given´
    #[test]
    fn the_source_is_the_pattern_as_given() {
        let p = compile("[a-z-[aeiou]]");
        assert_eq!(p.source(), "[a-z-[aeiou]]");
    }

    /// Claim: A clone of a compiled pattern matches what the original matched and carries its source.
    /// ´claim:regexp:a-clone-matches-what-the-original-matched´
    /// ´test:unit:a-clone-matches-what-the-original-matched´
    #[test]
    fn a_clone_matches_what_the_original_matched() {
        let p = compile("a+");
        let q = p.clone();
        assert!(q.is_match("aaa").expect("within budget"));
        assert_eq!(q.source(), p.source());
    }

    /// The conventions' own pattern, as it is denoted after the CDDL level
    /// of string escaping is undone.
    ///
    /// Claim: The conventions' namespace pattern admits labels and refuses the near misses around them.
    /// ´claim:regexp:the-namespace-pattern-recognizes-labels´
    /// ´test:unit:the-namespace-form-pattern-recognizes-labels´
    #[test]
    fn the_namespace_form_pattern_recognizes_labels() {
        let p = compile(r"[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+");
        assert!(p.is_match("com.example").expect("within budget"));
        assert!(p.is_match("com.example.thing").expect("within budget"));
        assert!(p.is_match("a.b").expect("within budget"));
        assert!(p.is_match("a-b.c").expect("within budget"));
        assert!(!p.is_match("com").expect("within budget"));
        assert!(!p.is_match("com.").expect("within budget"));
        assert!(!p.is_match(".com").expect("within budget"));
        assert!(!p.is_match("com.-example").expect("within budget"));
        assert!(!p.is_match("com..example").expect("within budget"));
    }

    /// The guard duty (´[PEERNETWORK-req:xchg:regexp-guard]´): a backtracking engine
    /// offers no linear-time bound, so the budget bounds the walk instead,
    /// and this checks the deterministic refusal rather than elapsed time.
    /// A refusal must never be disguised as "no match", since callers need
    /// to distinguish an exhausted search from a completed predicate.
    ///
    /// Claim: At 1000 operations five guard shapes refuse while duplicate alternatives complete false and nullable counted optionals complete true; at 100000 only the nested two-run x pattern refuses, and every completed result agrees with the independent oracle. Routing every XSD repetition through the counted search trades nested a-star on thirty a characters from 225 to 26450 operations, so it now refuses at 1000 and completes false at 100000.
    /// ´claim:regexp:the-budget-bounds-every-walk´
    /// ´test:unit:pathological-patterns´
    #[test]
    fn pathological_patterns() {
        let cases: &[(&str, String)] = &[
            ("(a+)+b", "a".repeat(30)),
            ("(a*)*b", "a".repeat(30)),
            ("(a|a)*b", "a".repeat(30)),
            ("(x+x+)+y", "x".repeat(30)),
            ("(a|b|ab)*c", "ab".repeat(20)),
            ("(a?){20}a{20}", "a".repeat(20)),
            ("([a-z]+)+$", "a".repeat(40)),
        ];

        assert_eq!(OPS_BUDGET, 100_000, "the production operation limit is part of this guard");
        let intermediate_limit = 1_000;
        assert_eq!(
            compile("a+b").regex.is_full_match_bounded("aaaab", intermediate_limit),
            Ok(true)
        );
        let mut refusals = Vec::new();
        for (pattern, subject) in cases {
            let compiled = compile(pattern);
            assert!(compiled.regex.is_full_match_bounded(subject, 1).is_err());
            let intermediate = compiled.regex.is_full_match_bounded(subject, intermediate_limit);
            let production = compiled.is_match(subject);
            let expected = super::oracle::accepts(pattern, subject);
            assert!(
                matches!(intermediate, Ok(answer) if answer == expected)
                    || matches!(intermediate, Err(regexml::Error::BudgetExceeded)),
                "{pattern}: {intermediate:?}"
            );
            assert!(
                matches!(production, Ok(answer) if answer == expected)
                    || matches!(production, Err(RegexpError::BudgetExhausted { .. })),
                "{pattern}: {production:?}"
            );
            refusals.push((intermediate.is_err(), production.is_err()));
        }
        assert_eq!(
            refusals,
            vec![
                (true, false),
                (true, false),
                (false, false),
                (true, true),
                (true, false),
                (false, false),
                (true, false)
            ]
        );
    }

    /// Claim: The independent automaton recognizes the hand-derived languages of the seven guard subjects and nullable counted families, including empty and nested alternatives.
    /// ´claim:regexp:the-oracle-agrees-with-language-facts´
    /// ´test:unit:oracle-language-facts´
    #[test]
    fn oracle_language_facts() {
        let accepts = super::oracle::accepts;
        for (pattern, subject, expected) in [
            ("(a+)+b", "a".repeat(30), false),
            ("(a*)*b", "a".repeat(30), false),
            ("(a|a)*b", "a".repeat(30), false),
            ("(x+x+)+y", "x".repeat(30), false),
            ("(a|b|ab)*c", "ab".repeat(20), false),
            ("(a?){20}a{20}", "a".repeat(20), true),
            ("([a-z]+)+$", "a".repeat(40), false),
        ] {
            assert_eq!(accepts(pattern, &subject), expected, "{pattern}");
        }
        for n in [0, 1, 2, 3, 5, 8, 20] {
            for length in 0..=2 * n + 2 {
                let subject = "a".repeat(length);
                for (pattern, expected) in [
                    (format!("(a?){{{n}}}a{{{n}}}"), (n..=2 * n).contains(&length)),
                    (format!("(a*){{{n}}}"), n > 0 || length == 0),
                    (format!("(|a){{{n}}}"), length <= n),
                    (format!("((a?){{2}}){{{n}}}"), length <= 2 * n),
                ] {
                    assert_eq!(accepts(&pattern, &subject), expected, "{pattern} / {length}");
                    assert!(!accepts(&pattern, &format!("{subject}b")), "{pattern}");
                }
            }
        }
        for min in 0..=4 {
            for max in min..=6 {
                for length in 0..=8 {
                    assert_eq!(accepts(&format!("(a?){{{min},{max}}}"), &"a".repeat(length)), length <= max);
                }
            }
        }
        for (pattern, subject, expected) in [
            ("(a?){2,}", "", true),
            ("((|a)b?){2,3}", "ababab", true),
            ("((|a)b?){2,3}", "aaaa", false),
            ("((a|b)?){3}", "bab", true),
            ("((a|b)?){3}", "baba", false),
            ("([a-z]+)+$", "abc$", true),
        ] {
            assert_eq!(accepts(pattern, subject), expected, "{pattern}");
        }
    }

    fn compare_nullable_patterns(patterns: Vec<String>) {
        let mut subjects = Vec::new();
        for length in 0..=5 {
            for bits in 0..(1 << length) {
                subjects.push(
                    (0..length)
                        .map(|bit| if bits & (1 << bit) == 0 { 'a' } else { 'b' })
                        .collect::<String>(),
                );
            }
        }
        subjects.extend((6..=42).map(|length| "a".repeat(length)));
        for pattern in patterns {
            let compiled = compile(&pattern);
            for subject in &subjects {
                assert_eq!(
                    compiled.is_match(subject).expect("bounded fixture completes"),
                    super::oracle::accepts(&pattern, subject),
                    "{pattern} / {subject:?}"
                );
            }
        }
    }

    /// Claim: At repetition count 0, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// ´claim:regexp:nullable-counts-preserve-membership´
    /// ´test:unit:nullable-counted-membership-0´
    #[test]
    fn nullable_counted_membership_0() {
        let n = 0;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: At repetition count 1, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-1´
    #[test]
    fn nullable_counted_membership_1() {
        let n = 1;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: At repetition count 2, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-2´
    #[test]
    fn nullable_counted_membership_2() {
        let n = 2;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: At repetition count 3, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-3´
    #[test]
    fn nullable_counted_membership_3() {
        let n = 3;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: At repetition count 5, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-5´
    #[test]
    fn nullable_counted_membership_5() {
        let n = 5;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: At repetition count 8, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-8´
    #[test]
    fn nullable_counted_membership_8() {
        let n = 8;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: At repetition count 20, five nullable shapes agree with the independent automaton over all binary subjects through length five and unary subjects through length 42, preserving empty-iteration and bound semantics.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-20´
    #[test]
    fn nullable_counted_membership_20() {
        let n = 20;
        compare_nullable_patterns(vec![
            format!("(a?){{{n}}}a{{{n}}}"),
            format!("(a*){{{n}}}"),
            format!("(|a){{{n}}}"),
            format!("((a?){{2}}){{{n}}}"),
            format!("(a?){{{n},}}"),
        ]);
    }

    /// Claim: All 25 nullable count ranges and two nested alternatives agree with the automaton on the same 100 subjects, preserving ranged and nested membership.
    /// (´claim:regexp:nullable-counts-preserve-membership´)
    /// ´test:unit:nullable-counted-membership-ranges´
    #[test]
    fn nullable_counted_membership_ranges() {
        let mut patterns = Vec::new();
        for min in 0..=4 {
            for max in min..=6 {
                patterns.push(format!("(a?){{{min},{max}}}"));
            }
        }
        patterns.extend(["((|a)b?){2,3}".into(), "((a|b)?){3}".into()]);
        compare_nullable_patterns(patterns);
    }

    /// Claim: Unsupported escapes, negated classes and nested or escaped class syntax refuse before they can supply a false reference answer; supported metacharacter escapes retain literal membership.
    /// ´claim:regexp:oracle-refuses-unsupported-syntax´
    /// ´test:unit:oracle-refuses-unsupported-syntax´
    #[test]
    fn oracle_refuses_unsupported_syntax() {
        for pattern in [
            r"\d", r"\D", r"\s", r"\S", r"\w", r"\W", r"\i", r"\I", r"\c", r"\C", r"\n", r"\r", r"\t", r"\p", r"\P", r"\a",
            "[^a]", r"[\a]", "[[a]", r"[a-\]", "[a-[]",
        ] {
            assert!(
                std::panic::catch_unwind(|| super::oracle::accepts(pattern, "")).is_err(),
                "{pattern}"
            );
        }
        for byte in b"\\|.-?*+{}()[]^" {
            let literal = char::from(*byte);
            assert!(super::oracle::accepts(&format!("\\{literal}"), &literal.to_string()));
        }
    }

    /// Nested quantifiers must compile without losing the required suffix,
    /// so the eager empty-string check cannot turn this pattern into an
    /// empty-string match. Duration is observed by the runner separately.
    ///
    /// Claim: Compiling nested quantifiers preserves their required suffix and rejects the empty subject.
    /// ´claim:regexp:compilation-preserves-required-suffix´
    /// ´test:unit:compilation-preserves-required-suffix´
    #[test]
    fn compilation_preserves_required_suffix() {
        let pattern = compile("(a+)+(b+)+(c+)+d");
        assert_eq!(pattern.source(), "(a+)+(b+)+(c+)+d");
        assert!(matches!(pattern.is_match(""), Ok(false)));
        assert!(matches!(pattern.is_match("abc"), Ok(false)));
        assert!(matches!(pattern.is_match("abcd"), Ok(true)));
    }
}
