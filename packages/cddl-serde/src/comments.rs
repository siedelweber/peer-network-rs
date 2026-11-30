//! Ordered comment values retained beside checked CDDL syntax.

use crate::ast::Cddl;
use crate::lex::CommentToken;

/// A comment's authored location relative to top-level rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommentPosition {
    /// Before the rule at this zero-based index.
    BeforeRule(usize),
    /// After the rule at this zero-based index.
    AfterRule(usize),
    /// After all rules.
    End,
}

impl CommentPosition {
    pub(crate) const fn order(self) -> (usize, u8) {
        match self {
            Self::BeforeRule(index) => (index, 0),
            Self::AfterRule(index) => (index, 1),
            Self::End => (usize::MAX, 2),
        }
    }
}

/// Plain comment text or a reserved comment with uninterpreted arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommentValue {
    /// Ordinary text, including any space following the semicolon.
    Text(String),
    /// A reserved name and its literal arguments; the notation crate assigns no meaning.
    Directive {
        /// Reserved spelling, without interpretation by this crate.
        name: String,
        /// Literal directive arguments.
        arguments: Vec<String>,
    },
}

/// One ordered comment of a schema value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// Where the comment is printed.
    pub position: CommentPosition,
    /// The uninterpreted comment value.
    pub value: CommentValue,
}

impl Comment {
    pub(crate) fn is_well_formed(&self) -> bool {
        let valid_chars = |text: &str| {
            text.chars()
                .all(|c| ('\u{20}'..='\u{7e}').contains(&c) || ('\u{80}'..='\u{10fffd}').contains(&c))
        };
        match &self.value {
            CommentValue::Text(text) => valid_chars(text) && !text.trim_start().starts_with("@pn-"),
            CommentValue::Directive { name, arguments } => {
                name.starts_with("@pn-")
                    && name.len() > 4
                    && valid_chars(name)
                    && !name.chars().any(char::is_whitespace)
                    && arguments
                        .iter()
                        .all(|arg| !arg.is_empty() && valid_chars(arg) && !arg.chars().any(char::is_whitespace))
            }
        }
    }
}

fn copy_text(value: &str) -> Result<String, std::collections::TryReserveError> {
    let mut out = String::new();
    out.try_reserve(value.len())?;
    out.push_str(value);
    Ok(out)
}

fn has_blank_line_between(text: &str) -> bool {
    let mut lines = text.split('\n').skip(1).peekable();
    while let Some(line) = lines.next() {
        // The last segment belongs to the comment's own line, not a blank line between rules.
        if lines.peek().is_some() && line.trim_matches([' ', '\t', '\r']).is_empty() {
            return true;
        }
    }
    false
}

pub(crate) fn collected(
    ast: &Cddl,
    tokens: Vec<CommentToken>,
    source: &str,
) -> Result<Vec<Comment>, std::collections::TryReserveError> {
    let mut next_rule = 0;
    let mut comments = Vec::new();
    comments.try_reserve(tokens.len())?;
    for token in tokens {
        while ast.rules.get(next_rule).is_some_and(|rule| rule.span.end <= token.span.start) {
            next_rule += 1;
        }
        let position = if ast
            .rules
            .get(next_rule)
            .is_some_and(|rule| rule.span.start <= token.span.start)
        {
            CommentPosition::BeforeRule(next_rule)
        } else if let Some(index) = next_rule.checked_sub(1)
            && !has_blank_line_between(&source[ast.rules[index].span.end..token.span.start])
        {
            CommentPosition::AfterRule(index)
        } else if next_rule < ast.rules.len() {
            CommentPosition::BeforeRule(next_rule)
        } else {
            CommentPosition::End
        };
        let trimmed = token.text.trim();
        let value = if trimmed.starts_with("@pn-") {
            let mut parts = trimmed.split_whitespace();
            let name = copy_text(parts.next().unwrap_or_default())?;
            let mut arguments = Vec::new();
            for part in parts {
                arguments.try_reserve(1)?;
                arguments.push(copy_text(part)?);
            }
            CommentValue::Directive { name, arguments }
        } else {
            CommentValue::Text(token.text)
        };
        comments.push(Comment { position, value });
    }
    Ok(comments)
}
