//! mod:module:print
//!
//! The normalized printer: a syntax tree back to CDDL, laid out one way.
//!
//! Two jobs. It renders a theory for a human reading a diagnostic, and it
//! renders a theory for a machine comparing two of them — which is why the
//! output is a *normal form* and not a reproduction. Type identity in this
//! crate is defined by this printer and by nothing else, so that there is
//! one definition of when two types are the same rather than two that can
//! drift apart.
//!
//! # The normal form
//!
//! - **One rule per line**, in source order, each line ending in a line
//!   feed. No blank lines, no indentation, no line wrapping: a rule is one
//!   line however long it is, so that a difference between two theories is
//!   a difference between two lines.
//! - **Comments are dropped.** They are `S` in the grammar, and the source
//!   they were written in is kept elsewhere, byte for byte.
//! - **Group entries are separated by `, `**, always, and never followed by
//!   a trailing comma. `optcom = S ["," S]` gives the comma no meaning, so
//!   normalizing it away is normalizing layout and not content.
//! - **Whitespace is one space where a space is wanted** and nowhere else:
//!   `{a: 1, b: 2}`, `[* text]`, `a<int, text>`.
//! - **Literals keep their spelling.** `0x18` does not become `24`, `1.0`
//!   does not become `1`, and an escape stays the escape that was written.
//!   Rewriting a literal would be rewriting the theory.
//!
//! # Where a space is not cosmetic
//!
//! Three of them are load bearing, because dropping them would change what
//! the text means when it is read back:
//!
//! - A control operator is printed as ` .name `, with the leading space,
//!   because `a.size` is one identifier (`id` admits interior dots).
//! - A range is printed as ` .. `, with both spaces, for the same reason:
//!   `min..max` would be one identifier.
//! - An occurrence indicator is followed by a space, because `*3` printed
//!   against the entry `3` would read back as the bound of a `*`.
//!
//! And two adjacencies are load bearing in the other direction: generic
//! arguments must touch their name (`a<int>`) and a tag must touch its
//! parenthesis (`#6.24(bstr)`), since the ABNF admits no `S` in either
//! place.
//!
//! # The fixed point
//!
//! Printing is idempotent through a reparse: for every document the parser
//! accepts, `print(parse(x))` parses, and printing *that* tree gives the
//! same text. The property is asserted over the RFC's own documents and
//! over a snippet per production; it is what makes the printed form usable
//! as an identity.

use super::ast::{
    Cddl, GenericArgs, GenericParams, Group, GroupChoice, GroupEntry, GroupEntryKind, MemberKey, MemberKeyKind, Occur, OccurKind,
    Operator, Rule, RuleBody, Type, Type1, Type2, Type2Kind, Uint, Value, ValueKind,
};

/// A bounded print refusal, kept separate from syntax failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PrintFailure {
    Output,
    Work,
    Depth,
    Overflow,
    Allocation,
}

struct PrintBounds {
    output: usize,
    work: usize,
    depth: usize,
}

struct Output<'a> {
    text: &'a mut String,
    bounds: Option<PrintBounds>,
    work: usize,
    depth: usize,
    failure: Option<PrintFailure>,
    frozen: bool,
}

impl<'a> Output<'a> {
    fn new(text: &'a mut String, bounds: Option<PrintBounds>) -> Self {
        Self {
            text,
            bounds,
            work: 0,
            depth: 0,
            failure: None,
            frozen: false,
        }
    }

    fn visit(&mut self) {
        if self.failure.is_some() {
            return;
        }
        let Some(work) = self.work.checked_add(1) else {
            self.failure = Some(PrintFailure::Overflow);
            return;
        };
        self.work = work;
        if self.bounds.as_ref().is_some_and(|bounds| self.work > bounds.work) {
            self.failure = Some(PrintFailure::Work);
        }
    }

    fn enter(&mut self) -> bool {
        self.visit();
        if self.failure.is_some() {
            return false;
        }
        let Some(depth) = self.depth.checked_add(1) else {
            self.failure = Some(PrintFailure::Overflow);
            return false;
        };
        self.depth = depth;
        if self.bounds.as_ref().is_some_and(|bounds| self.depth > bounds.depth) {
            self.depth -= 1;
            self.failure = Some(PrintFailure::Depth);
            return false;
        }
        true
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn push(&mut self, value: char) {
        let mut buf = [0; 4];
        self.push_str(value.encode_utf8(&mut buf));
    }

    fn push_str(&mut self, value: &str) {
        if self.failure.is_some() {
            return;
        }
        if self.bounds.is_none() {
            self.text.push_str(value);
            return;
        }
        let Some(length) = self.text.len().checked_add(value.len()) else {
            self.failure = Some(PrintFailure::Overflow);
            return;
        };
        if self.bounds.as_ref().is_some_and(|bounds| length > bounds.output) {
            self.failure = Some(PrintFailure::Output);
            return;
        }
        if self.text.try_reserve(value.len()).is_err() {
            self.failure = Some(PrintFailure::Allocation);
            return;
        }
        self.text.push_str(value);
    }
}

/// Print the same syntax through the existing printer under caller bounds.
pub(crate) fn print_bounded(cddl: &Cddl, output: usize, work: usize, depth: usize) -> Result<(String, usize), PrintFailure> {
    let mut text = String::new();
    let (failure, used) = {
        let mut out = Output::new(
            &mut text,
            Some(PrintBounds {
                output,
                work,
                depth: depth.min(crate::parse::MAX_PARSE_DEPTH),
            }),
        );
        out.frozen = true;
        for (index, rule) in cddl.rules.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.visit();
            print_rule_inner(rule, &mut out);
            out.push('\n');
            if out.failure.is_some() {
                break;
            }
        }
        (out.failure, out.work)
    };
    match failure {
        Some(failure) => Err(failure),
        None => Ok((text, used)),
    }
}

/// A type, for a diagnostic that names one.
pub fn print_type(ty: &Type, text: &mut String) {
    print_type_inner(ty, &mut Output::new(text, None));
}

/// One `type2`, for a diagnostic naming the form at a position.
pub fn print_type2(ty: &Type2, text: &mut String) {
    print_type2_inner(ty, &mut Output::new(text, None));
}

/// One group entry, for the companion display and for diagnostics.
pub fn print_group_entry(entry: &GroupEntry, text: &mut String) {
    print_group_entry_inner(entry, &mut Output::new(text, None));
}

/// A whole document in normal form, one rule per line.
#[must_use]
pub fn print(cddl: &Cddl) -> String {
    let mut text = String::new();
    let mut out = Output::new(&mut text, None);
    for rule in &cddl.rules {
        print_rule_inner(rule, &mut out);
        out.push('\n');
    }
    text
}

/// One rule, without its line feed.
fn print_rule_inner(rule: &Rule, out: &mut Output<'_>) {
    out.push_str(&rule.name.text);
    if let Some(params) = &rule.params {
        print_generic_params_inner(params, out);
    }
    out.push(' ');
    out.push_str(rule.assign.as_str());
    out.push(' ');
    match &rule.body {
        RuleBody::Type(ty) => print_type_inner(ty, out),
        RuleBody::Group(entry) => print_group_entry_inner(entry, out),
    }
}

/// A type, for a diagnostic that names one.
fn print_type_inner(ty: &Type, out: &mut Output<'_>) {
    for (index, choice) in ty.choices.iter().enumerate() {
        if index > 0 {
            out.push_str(" / ");
        }
        print_type1_inner(choice, out);
    }
}

fn print_generic_params_inner(params: &GenericParams, out: &mut Output<'_>) {
    out.push('<');
    for (index, name) in params.names.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&name.text);
    }
    out.push('>');
}

/// Generic arguments, which must touch the name in front of them.
fn print_generic_args_inner(args: &GenericArgs, out: &mut Output<'_>) {
    out.push('<');
    for (index, arg) in args.args.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        print_type1_inner(arg, out);
    }
    out.push('>');
}

fn print_generic_args_opt_inner(args: Option<&GenericArgs>, out: &mut Output<'_>) {
    if let Some(args) = args {
        print_generic_args_inner(args, out);
    }
}

/// One `type1`. The spaces printed around an operator are the load-bearing
/// ones of the normal form, never cosmetic.
fn print_type1_inner(type1: &Type1, out: &mut Output<'_>) {
    print_type2_inner(&type1.target, out);
    if let Some(operation) = &type1.operation {
        // Numeric endpoints need no separating spaces; keep the published
        // conventions' range spelling in frozen text. Names still need spaces.
        let frozen_numeric_range = out.frozen
            && matches!(
                &type1.target.kind,
                Type2Kind::Value(Value {
                    kind: ValueKind::Number(_),
                    ..
                })
            )
            && matches!(
                &operation.operand.kind,
                Type2Kind::Value(Value {
                    kind: ValueKind::Number(_),
                    ..
                })
            );
        match &operation.operator {
            Operator::RangeInclusive if frozen_numeric_range => out.push_str(".."),
            Operator::RangeExclusive if frozen_numeric_range => out.push_str("..."),
            Operator::RangeInclusive => out.push_str(" .. "),
            Operator::RangeExclusive => out.push_str(" ... "),
            Operator::Control(name) => {
                out.push_str(" .");
                out.push_str(&name.text);
                out.push(' ');
            }
        }
        print_type2_inner(&operation.operand, out);
    }
}

/// One `type2`, for a diagnostic naming the form at a position.
///
/// A tag's head touches its parenthesis, and generic arguments touch their
/// name: the ABNF admits no `S` in either place.
fn print_type2_inner(type2: &Type2, out: &mut Output<'_>) {
    if !out.enter() {
        return;
    }
    match &type2.kind {
        Type2Kind::Value(value) => print_value_inner(value, out),
        Type2Kind::Typename { name, args } => {
            out.push_str(&name.text);
            print_generic_args_opt_inner(args.as_ref(), out);
        }
        Type2Kind::Parenthesized(inner) => {
            out.push('(');
            print_type_inner(inner, out);
            out.push(')');
        }
        Type2Kind::Map(group) => {
            out.push('{');
            if out.frozen && out.depth == 1 {
                out.push('\n');
                for (choice_index, choice) in group.choices.iter().enumerate() {
                    if choice_index > 0 {
                        out.push_str("  //\n");
                    }
                    for (index, entry) in choice.entries.iter().enumerate() {
                        out.push_str("  ");
                        print_group_entry_inner(entry, out);
                        if index + 1 < choice.entries.len() {
                            out.push(',');
                        }
                        out.push('\n');
                    }
                }
            } else {
                print_group_inner(group, out);
            }
            out.push('}');
        }
        Type2Kind::Array(group) => {
            out.push('[');
            print_group_inner(group, out);
            out.push(']');
        }
        Type2Kind::Unwrap { name, args } => {
            out.push('~');
            out.push_str(&name.text);
            print_generic_args_opt_inner(args.as_ref(), out);
        }
        Type2Kind::EnumInline(group) => {
            out.push_str("&(");
            print_group_inner(group, out);
            out.push(')');
        }
        Type2Kind::EnumGroup { name, args } => {
            out.push('&');
            out.push_str(&name.text);
            print_generic_args_opt_inner(args.as_ref(), out);
        }
        Type2Kind::Tagged { number, inner } => {
            out.push_str("#6");
            print_ai_inner(number.as_ref(), out);
            out.push('(');
            print_type_inner(inner, out);
            out.push(')');
        }
        Type2Kind::Representation { major, ai } => {
            out.push('#');
            out.push_str(&major.to_string());
            print_ai_inner(ai.as_ref(), out);
        }
        Type2Kind::Any => out.push('#'),
    }
    out.leave();
}

fn print_ai_inner(ai: Option<&Uint>, out: &mut Output<'_>) {
    if let Some(ai) = ai {
        out.push('.');
        out.push_str(&ai.text);
    }
}

fn print_group_inner(group: &Group, out: &mut Output<'_>) {
    for (index, choice) in group.choices.iter().enumerate() {
        if index > 0 {
            out.push_str(" // ");
        }
        print_group_choice_inner(choice, out);
    }
}

fn print_group_choice_inner(choice: &GroupChoice, out: &mut Output<'_>) {
    for (index, entry) in choice.entries.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        print_group_entry_inner(entry, out);
    }
}

/// One group entry, for the companion display and for diagnostics.
///
/// The space after an occurrence indicator is load bearing, not layout: it is
/// what keeps the entry from reading back as the indicator's bound.
fn print_group_entry_inner(entry: &GroupEntry, out: &mut Output<'_>) {
    if !out.enter() {
        return;
    }
    if let Some(occur) = &entry.occur {
        print_occur_inner(occur, out);
        out.push(' ');
    }
    match &entry.kind {
        GroupEntryKind::Member { key, value } => {
            if let Some(key) = key {
                print_member_key_inner(key, out);
            }
            print_type_inner(value, out);
        }
        GroupEntryKind::Inline(group) => {
            out.push('(');
            print_group_inner(group, out);
            out.push(')');
        }
    }
    out.leave();
}

/// An occurrence indicator, whose bounds touch the star: `occur` admits no
/// `S` inside it.
fn print_occur_inner(occur: &Occur, out: &mut Output<'_>) {
    match &occur.kind {
        OccurKind::Bounded { min, max } => {
            if let Some(min) = min {
                out.push_str(&min.text);
            }
            out.push('*');
            if let Some(max) = max {
                out.push_str(&max.text);
            }
        }
        OccurKind::OneOrMore => out.push('+'),
        OccurKind::Optional => out.push('?'),
    }
}

fn print_member_key_inner(key: &MemberKey, out: &mut Output<'_>) {
    match &key.kind {
        MemberKeyKind::Type { key, cut } => {
            print_type1_inner(key, out);
            if *cut {
                out.push_str(" ^");
            }
            out.push_str(" => ");
        }
        MemberKeyKind::Bareword(name) => {
            out.push_str(&name.text);
            out.push_str(": ");
        }
        MemberKeyKind::Value(value) => {
            print_value_inner(value, out);
            out.push_str(": ");
        }
    }
}

fn print_value_inner(value: &Value, out: &mut Output<'_>) {
    match &value.kind {
        ValueKind::Number(number) => out.push_str(&number.text),
        ValueKind::Text(text) => {
            out.push('"');
            out.push_str(text);
            out.push('"');
        }
        ValueKind::Bytes { qual, raw } => {
            out.push_str(qual.as_str());
            out.push('\'');
            out.push_str(raw);
            out.push('\'');
        }
    }
}

/// Whether an assignment operator settles which kind of rule it heads.
///
/// Offered here rather than inferred at each call: `=` does not, which is
/// what makes the parser's fallback necessary and the printer's fidelity
/// on that fallback worth asserting.
#[cfg(test)]
#[must_use]
pub(crate) fn assignment_is_unambiguous(assign: super::ast::Assign) -> bool {
    assign != super::ast::Assign::Plain
}

#[cfg(test)]
mod tests {
    use super::super::ast::Assign;
    use super::super::parse::{CORPUS, parse};
    use super::*;

    /// A snippet per production family, in already-normal form where the
    /// normal form is the obvious one.
    const TOUR: &[&str] = &[
        "a = 1",
        "a = -42",
        "a = 0x2a",
        "a = 0b1010",
        "a = 1.5",
        "a = 1e3",
        "a = 0x1.8p3",
        "a = \"text\"",
        "a = \"a\\\"b\"",
        "a = ''",
        "a = h'0f0f'",
        "a = b64'aGk='",
        "a = int / text / bool",
        "a = 1 .. 10",
        "a = 1 ... 10",
        "a = min .. max",
        "a = text .size 4",
        "a = text .regexp \"a+\"",
        "a = (int)",
        "a = {}",
        "a = []",
        "a = {b: 1}",
        "a = {b: 1, c: 2}",
        "a = {b: 1 // c: 2}",
        "a = {b: 1 // }",
        "a = [1, 2, 3]",
        "a = ~b",
        "a = &(x: 1, y: 2)",
        "a = &b",
        "a = #",
        "a = #2",
        "a = #7.25",
        "a = #6(bstr)",
        "a = #6.24(bstr)",
        "a = #6.0x18(bstr)",
        "a = [* b]",
        "a = [+ b]",
        "a = [? b]",
        "a = [2* b]",
        "a = [*3 b]",
        "a = [2*3 b]",
        "a = {* text => any}",
        "a = {b ^ => 1}",
        "a = {1: 2}",
        "a = {\"b\": 1}",
        "a = {h'ff': 1}",
        "a<b, c> = [b, c]",
        "a = messages<int, text>",
        "a = ~envelope<int>",
        "a = &choices<int>",
        "a /= text",
        "a //= (b: 1)",
        "a = (b: 1, c: 2)",
        "a = * text",
        "a = [#6, (b)]",
        "a = [(b, c)]",
        "$socket /= text",
        "$$plug //= (sack: true)",
        "a = 1\nb = 2",
    ];

    fn normalize(source: &str) -> String {
        match parse(source) {
            Ok(cddl) => print(&cddl),
            Err(error) => panic!("expected {source:?} to parse, but: {error}"),
        }
    }

    /// The property the printed form has to have to be an identity:
    /// normalizing a normalized document changes nothing.
    fn assert_fixed_point(what: &str, source: &str) {
        let once = normalize(source);
        let twice = normalize(&once);
        assert_eq!(once, twice, "{what} is not a fixed point");
    }

    /// Claim: Printing a printed document changes nothing, which is what makes the normal form an identity.
    /// ´claim:print:the-printed-form-is-a-fixed-point´
    /// ´test:unit:every-corpus-document-reaches-a-fixed-point´
    #[test]
    fn every_corpus_document_reaches_a_fixed_point() {
        for (what, source) in CORPUS {
            assert_fixed_point(what, source);
        }
    }

    /// Claim: Each production-tour fixture reaches the printer's fixed point, protecting normalized identities across the exercised grammar forms.
    /// (´claim:print:the-printed-form-is-a-fixed-point´)
    /// ´test:unit:every-production-reaches-a-fixed-point´
    #[test]
    fn every_production_reaches_a_fixed_point() {
        for source in TOUR {
            assert_fixed_point(source, source);
        }
    }

    /// Not required for the fixed point, but it keeps the snippets honest
    /// about what the normal form actually is.
    ///
    /// Claim: Each production's snippet is written in the very normal form the printer produces for it.
    /// ´claim:print:the-tour-snippets-are-already-normal´
    /// ´test:unit:the-tour-is-already-in-normal-form´
    #[test]
    fn the_tour_is_already_in_normal_form() {
        for source in TOUR {
            assert_eq!(normalize(source), format!("{source}\n"), "{source}");
        }
    }

    /// Claim: The printer puts one rule on each line.
    /// ´claim:print:one-rule-to-a-line´
    /// ´test:unit:one-rule-to-a-line´
    #[test]
    fn one_rule_to_a_line() {
        assert_eq!(normalize("a = 1 b = 2 c = 3"), "a = 1\nb = 2\nc = 3\n");
    }

    /// Claim: Comments are exposition and do not survive printing.
    /// ´claim:print:comments-do-not-survive-printing´
    /// ´test:unit:comments-do-not-survive-normalization´
    #[test]
    fn comments_do_not_survive_normalization() {
        assert_eq!(normalize("; leading\na = 1 ; trailing\n"), "a = 1\n");
    }

    /// Claim: A separator the grammar leaves optional is printed as a comma, and a trailing one is dropped.
    /// ´claim:print:an-optional-comma-becomes-a-comma´
    /// ´test:unit:optional-commas-become-commas´
    #[test]
    fn optional_commas_become_commas() {
        assert_eq!(normalize("a = {b: 1 c: 2}"), "a = {b: 1, c: 2}\n");
        assert_eq!(normalize("a = {b: 1, c: 2,}"), "a = {b: 1, c: 2}\n");
        assert_eq!(normalize("a = [1 2]"), "a = [1, 2]\n");
    }

    /// Claim: Whatever whitespace the source carried collapses to the one spelling.
    /// ´claim:print:whitespace-collapses´
    /// ´test:unit:whitespace-collapses-to-the-normal-form´
    #[test]
    fn whitespace_collapses_to_the_normal_form() {
        assert_eq!(normalize("a   =   {   b   :   1   }"), "a = {b: 1}\n");
        assert_eq!(normalize("a\n=\n1"), "a = 1\n");
    }

    /// Claim: A literal is printed in the spelling it was written in, its base and its escapes included.
    /// ´claim:print:a-literal-keeps-its-spelling´
    /// ´test:unit:literals-keep-the-spelling-they-were-given´
    #[test]
    fn literals_keep_the_spelling_they_were_given() {
        assert_eq!(normalize("a = 0x18"), "a = 0x18\n");
        assert_eq!(normalize("a = 1.0"), "a = 1.0\n");
        assert_eq!(normalize("a = 1E5"), "a = 1E5\n");
        assert_eq!(normalize("a = \"\\q\""), "a = \"\\q\"\n");
    }

    /// Printed without the leading space, this would read back as the single
    /// name `text.size`.
    ///
    /// Claim: A control operator keeps the space before it, without which it would read back as one name.
    /// ´claim:print:a-control-operator-keeps-its-space´
    /// ´test:unit:a-control-operator-keeps-the-space-that-makes-it-one´
    #[test]
    fn a_control_operator_keeps_the_space_that_makes_it_one() {
        let printed = normalize("a = text .size 4");
        assert_eq!(printed, "a = text .size 4\n");
        let reparsed = normalize(&printed);
        assert_eq!(reparsed, printed);
    }

    /// `min..max` is one name and was never a range at all; written with the
    /// spaces it is one, and it stays one.
    ///
    /// Claim: A range over names keeps the spaces that tell it from a single name.
    /// ´claim:print:a-range-over-names-keeps-its-spaces´
    /// ´test:unit:a-range-over-names-keeps-its-spaces´
    #[test]
    fn a_range_over_names_keeps_its_spaces() {
        let printed = normalize("a = min..max");
        assert_eq!(printed, "a = min..max\n");
        assert_eq!(normalize("a = min .. max"), "a = min .. max\n");
    }

    /// The bounds stay against the star, and the space that stops the entry
    /// joining the bound stays too.
    ///
    /// Claim: An occurrence indicator keeps its bounds against the star and the space that holds the entry off.
    /// ´claim:print:an-occurrence-keeps-its-bounds-against-the-star´
    /// ´test:unit:an-occurrence-indicator-keeps-its-bounds-against-the-star´
    #[test]
    fn an_occurrence_indicator_keeps_its_bounds_against_the_star() {
        assert_eq!(normalize("a = [2*3 b]"), "a = [2*3 b]\n");
        assert_eq!(normalize("a = [* 3]"), "a = [* 3]\n");
    }

    /// Claim: Generic parameters and arguments are printed against the name they belong to.
    /// ´claim:print:generic-arguments-stay-against-their-name´
    /// ´test:unit:generic-arguments-stay-against-their-name´
    #[test]
    fn generic_arguments_stay_against_their_name() {
        assert_eq!(normalize("a = m<int, text>"), "a = m<int, text>\n");
        assert_eq!(normalize("m<x> = [x]"), "m<x> = [x]\n");
    }

    /// A head held off its parenthesis by a space is not a tag but two group
    /// entries, and printing must not let them join into one.
    ///
    /// Claim: A tag is printed against its parenthesis, and two entries a space held apart are not joined into one.
    /// ´claim:print:a-tag-stays-against-its-parenthesis´
    /// ´test:unit:a-tag-stays-against-its-parenthesis´
    #[test]
    fn a_tag_stays_against_its_parenthesis() {
        assert_eq!(normalize("a = #6.24(bstr)"), "a = #6.24(bstr)\n");
        assert_eq!(normalize("a = [#6 (b)]"), "a = [#6, (b)]\n");
    }

    /// Claim: A plain rule prints back as the reading it was parsed under, type and group alike.
    /// ´claim:print:both-readings-of-a-plain-rule-survive´
    /// ´test:unit:the-two-readings-of-an-equals-rule-both-survive-a-round-trip´
    #[test]
    fn the_two_readings_of_an_equals_rule_both_survive_a_round_trip() {
        assert_eq!(normalize("a = (1)"), "a = (1)\n");
        assert_eq!(normalize("a = (1, 2)"), "a = (1, 2)\n");
        assert_eq!(normalize("a = ( rater: text )"), "a = (rater: text)\n");
    }

    /// Claim: The standard's own reputon documents print as the normal form of what they say.
    /// ´claim:print:the-standards-examples-normalize-as-written´
    /// ´test:unit:the-verbose-and-compact-reputon-definitions-normalize-as-written´
    #[test]
    fn the_verbose_and_compact_reputon_definitions_normalize_as_written() {
        let (_, verbose) = CORPUS[0];
        let printed = normalize(verbose);
        assert!(printed.starts_with("reputation-object = {reputation-context, reputon-list}\n"));
        assert!(printed.contains("ext-value = (text => any)\n"));

        let (_, compact) = CORPUS[1];
        let printed = normalize(compact);
        assert!(printed.starts_with("reputation-object = {application: text, reputons: [* reputon]}\n"));
        assert!(printed.contains("* text => any"));
    }

    /// Claim: The standard's prelude prints as its forty rules, first to last.
    /// ´claim:print:the-prelude-normalizes-to-forty-lines´
    /// ´test:unit:the-prelude-normalizes-to-forty-lines´
    #[test]
    fn the_prelude_normalizes_to_forty_lines() {
        let (_, prelude) = CORPUS[2];
        let printed = normalize(prelude);
        assert_eq!(printed.lines().count(), 40);
        assert!(printed.starts_with("any = #\n"));
        assert!(printed.contains("decfrac = #6.4([e10: int, m: integer])\n"));
        assert!(printed.ends_with("undefined = #7.23\n"));
    }

    /// Claim: Only an augmenting assignment settles whether a rule is a type or a group.
    /// ´claim:print:only-an-augmenting-assignment-settles-a-kind´
    /// ´test:unit:only-the-augmenting-assignments-settle-a-rules-kind´
    #[test]
    fn only_the_augmenting_assignments_settle_a_rules_kind() {
        assert!(!assignment_is_unambiguous(Assign::Plain));
        assert!(assignment_is_unambiguous(Assign::TypeChoice));
        assert!(assignment_is_unambiguous(Assign::GroupChoice));
    }
}
