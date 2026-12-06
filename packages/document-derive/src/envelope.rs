//! One fixed stamped envelope over a declared structural body.

use crate::document::{Kind, Member, parse_member, parse_rule};
use proc_macro2::{Span, TokenStream};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::{Expr, ExprLit, Fields, ItemStruct, Lit, Meta, Path, Token, Type, parse::Parser};

pub(super) struct Settings {
    pub(super) owner: syn::LitStr,
    pub(super) namespace: Path,
    pub(super) major: u64,
    pub(super) stamp_relation: Path,
    pub(super) cases: Path,
    pub(super) schemas: Path,
    pub(super) case_type: Type,
    pub(super) operation: Path,
    pub(super) assignment: Path,
    pub(super) evidence: Path,
    pub(super) name_role: Option<Path>,
}

fn path(value: &Expr, name: &str) -> syn::Result<Path> {
    if let Expr::Path(path) = value {
        Ok(path.path.clone())
    } else {
        Err(syn::Error::new_spanned(
            value,
            format!("envelope attribute {name} must be a path"),
        ))
    }
}

fn owner_string(value: &Expr) -> syn::Result<syn::LitStr> {
    let Expr::Lit(ExprLit {
        lit: Lit::Str(value), ..
    }) = value
    else {
        return Err(syn::Error::new_spanned(value, "envelope attribute owner must be a string"));
    };
    Ok(value.clone())
}

fn settings(args: TokenStream) -> syn::Result<Settings> {
    let entries = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args)?;
    let (
        mut owner,
        mut namespace,
        mut major,
        mut stamp_relation,
        mut cases,
        mut schemas,
        mut case_type,
        mut operation,
        mut assignment,
        mut evidence,
        mut name_role,
    ) = (None, None, None, None, None, None, None, None, None, None, None);
    for entry in entries {
        let Meta::NameValue(pair) = entry else {
            return Err(syn::Error::new_spanned(entry, "envelope attribute expects named settings"));
        };
        if pair.path.is_ident("owner") {
            if owner.replace(owner_string(&pair.value)?).is_some() {
                return Err(syn::Error::new_spanned(pair, "envelope attribute repeats owner"));
            }
        } else if pair.path.is_ident("major") {
            let Expr::Lit(ExprLit {
                lit: Lit::Int(value), ..
            }) = &pair.value
            else {
                return Err(syn::Error::new_spanned(
                    &pair.value,
                    "envelope attribute major must be an unsigned integer",
                ));
            };
            if major.replace(value.base10_parse::<u64>()?).is_some() {
                return Err(syn::Error::new_spanned(pair, "envelope attribute repeats major"));
            }
        } else {
            let name = &pair.path;
            let value = path(
                &pair.value,
                if name.is_ident("stamp_relation") {
                    "stamp_relation"
                } else {
                    "setting"
                },
            )?;
            let slot = if name.is_ident("namespace") {
                &mut namespace
            } else if name.is_ident("stamp_relation") {
                &mut stamp_relation
            } else if name.is_ident("cases") {
                &mut cases
            } else if name.is_ident("schemas") {
                &mut schemas
            } else if name.is_ident("case_type") {
                &mut case_type
            } else if name.is_ident("operation") {
                &mut operation
            } else if name.is_ident("assignment") {
                &mut assignment
            } else if name.is_ident("evidence") {
                &mut evidence
            } else if name.is_ident("name_role") {
                &mut name_role
            } else {
                return Err(syn::Error::new_spanned(name, "envelope attribute has an unknown setting"));
            };
            if slot.replace(value).is_some() {
                return Err(syn::Error::new_spanned(pair, "envelope attribute repeats a setting"));
            }
        }
    }
    let needed = |slot: Option<Path>, name: &str| {
        slot.ok_or_else(|| syn::Error::new(Span::call_site(), format!("envelope attribute requires {name}")))
    };
    let case_path = needed(case_type, "case_type")?;
    Ok(Settings {
        owner: owner.ok_or_else(|| syn::Error::new(Span::call_site(), "envelope attribute requires owner"))?,
        namespace: needed(namespace, "namespace")?,
        major: major.ok_or_else(|| syn::Error::new(Span::call_site(), "envelope attribute requires major"))?,
        stamp_relation: stamp_relation.unwrap_or_else(|| syn::parse_quote!(::pn_envelope::StampRelation::SameMajor)),
        cases: needed(cases, "cases")?,
        schemas: needed(schemas, "schemas")?,
        case_type: Type::Path(syn::TypePath {
            attrs: Vec::new(),
            qself: None,
            path: case_path,
        }),
        operation: needed(operation, "operation")?,
        assignment: needed(assignment, "assignment")?,
        evidence: needed(evidence, "evidence")?,
        name_role,
    })
}

pub(super) fn expand(args: TokenStream, item: TokenStream) -> TokenStream {
    match expand_checked(args, item) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

// Justified: one expansion checks the whole-body declaration and its envelope settings together.
#[allow(clippy::too_many_lines)]
fn expand_checked(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let settings = settings(args)?;
    let mut input: ItemStruct = syn::parse2(item)?;
    let mut rule_attrs = Vec::new();
    input.attrs.retain(|attr| {
        if attr.path().is_ident("body_rule") {
            rule_attrs.push(attr.clone());
            false
        } else {
            true
        }
    });
    if rule_attrs.len() > 1 {
        return Err(syn::Error::new_spanned(&input, "envelope repeats body_rule"));
    }
    let rule = rule_attrs.first().map(parse_rule).transpose()?;
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "envelope attribute does not support generics or lifetimes",
        ));
    }
    if input.attrs.iter().any(|attr| {
        attr.path().is_ident("serde")
            || attr.path().is_ident("derive")
            || attr.path().is_ident("cfg")
            || attr.path().is_ident("cfg_attr")
    }) {
        return Err(syn::Error::new_spanned(
            &input,
            "envelope attribute cannot use derives, serde or cfg customization",
        ));
    }
    let Fields::Named(fields) = &input.fields else {
        return Err(syn::Error::new_spanned(
            &input,
            "envelope attribute requires a named-field struct",
        ));
    };
    let members = fields
        .named
        .iter()
        .cloned()
        .map(|field| parse_member(field, true))
        .collect::<syn::Result<Vec<Member>>>()?;
    if members.is_empty() {
        return Err(syn::Error::new_spanned(&input, "envelope body requires at least one field"));
    }
    let has_rows = members
        .iter()
        .any(|member| matches!(member.kind, Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. }));
    if has_rows {
        if members.len() != 1 || !matches!(members[0].kind, Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. }) {
            let message = if members.iter().any(|member| matches!(member.kind, Kind::Sequence { .. })) {
                "document sequence cannot coexist with positional fields"
            } else {
                "document whole body rows cannot coexist with positional fields"
            };
            return Err(syn::Error::new_spanned(&input, message));
        }
        if matches!(members[0].kind, Kind::Maps(_, _) | Kind::Sequence { .. }) {
            if rule.is_some() {
                let message = if matches!(members[0].kind, Kind::Maps(_, _)) {
                    "document Maps cannot have body_rule"
                } else {
                    "document sequence cannot have body_rule"
                };
                return Err(syn::Error::new_spanned(&input, message));
            }
        } else {
            let Some(rule_ref) = &rule else {
                return Err(syn::Error::new_spanned(&input, "document rows require body_rule"));
            };
            if rule_ref.fields.len() != 1 || rule_ref.fields[0] != members[0].ident {
                return Err(syn::Error::new_spanned(
                    &input,
                    "document rows body_rule must name the sole rows field",
                ));
            }
        }
    } else if rule.is_some() {
        return Err(syn::Error::new_spanned(
            &input,
            "envelope body_rule requires complete body rows",
        ));
    }
    for (index, member) in members.iter().enumerate() {
        if settings.name_role.is_some() && matches!(member.ident.unraw().to_string().as_str(), "name" | "__pn_name") {
            return Err(syn::Error::new_spanned(
                &member.ident,
                format!("envelope field name {} is reserved", member.ident),
            ));
        }
        if !has_rows
            && member.place
                != u64::try_from(index).map_err(|_| syn::Error::new_spanned(&member.field, "body position exceeds u64"))?
        {
            return Err(syn::Error::new_spanned(
                &member.field,
                "envelope body positions must be contiguous from zero",
            ));
        }
    }
    Ok(crate::document::expand_envelope_checked(settings, input, members, rule))
}

#[cfg(test)]
mod tests {
    use super::{expand_checked, settings};
    use quote::{ToTokens, format_ident, quote};

    #[test]
    /// ´test:unit:rows-declaration-errors´
    fn rows_declaration_errors() {
        let args = quote!(
            owner = "ENVELOPE",
            namespace = ExampleNamespace,
            major = 0,
            cases = CASES,
            schemas = SCHEMAS,
            case_type = ExampleCase,
            operation = ExampleOperation,
            assignment = assignment,
            evidence = EVIDENCE
        );
        let invalid = [
            quote!(
                #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                struct Bad {
                    #[field(body, body = 0, rows(arrays, cells(reference, reference)))]
                    pairs: Vec<([u8; 32], [u8; 32])>,
                }
            ),
            quote!(
                #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                struct Bad {
                    #[field(body, rows(arrays, cells(reference, reference)))]
                    pairs: Vec<([u8; 32], [u8; 32])>,
                    #[field(body, rows(arrays, cells(reference, reference)))]
                    more: Vec<([u8; 32], [u8; 32])>,
                }
            ),
            quote!(
                #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                struct Bad {
                    #[field(body, rows(arrays, cells(reference, reference)))]
                    pairs: Vec<([u8; 31], [u8; 32])>,
                }
            ),
            quote!(
                #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                struct Bad {
                    #[field(body, rows(map, cells(reference, reference)))]
                    pairs: Vec<([u8; 32], [u8; 32])>,
                }
            ),
        ];
        for item in invalid {
            let error = expand_checked(args.clone(), item).expect_err("unsupported row declaration");
            assert!(error.to_string().contains("document"), "{error}");
        }
    }

    fn envelope_args() -> proc_macro2::TokenStream {
        quote!(
            owner = "ENVELOPE",
            namespace = ExampleNamespace,
            major = 0,
            cases = CASES,
            schemas = SCHEMAS,
            case_type = ExampleCase,
            operation = ExampleOperation,
            assignment = assignment,
            evidence = EVIDENCE
        )
    }

    #[test]
    /// ´test:unit:envelope-stamp-relation-operand´
    fn envelope_stamp_relation_operand() {
        let args = envelope_args();
        let default = settings(args.clone()).unwrap_or_else(|error| panic!("default relation: {error}"));
        assert_eq!(
            default.stamp_relation.to_token_stream().to_string(),
            ":: pn_envelope :: StampRelation :: SameMajor"
        );
        let malformed = settings(quote!(#args, stamp_relation = 7))
            .err()
            .expect("refuse malformed relation");
        assert_eq!(malformed.to_string(), "envelope attribute stamp_relation must be a path");
        let duplicate = settings(quote!(#args, stamp_relation = Relation::SameMajor, stamp_relation = Relation::SameMajor))
            .err()
            .expect("refuse repeated relation");
        assert_eq!(duplicate.to_string(), "envelope attribute repeats a setting");
        let unknown = settings(quote!(#args, stamp_policy = Relation::SameMajor))
            .err()
            .expect("refuse unknown setting");
        assert_eq!(unknown.to_string(), "envelope attribute has an unknown setting");
    }

    /// ´test:unit:flat-sequence-envelope-diagnostics´
    #[test]
    fn flat_sequence_envelope_diagnostics() {
        let cases = [
            (
                quote!(
                    struct Bad {
                        #[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
                        words: Vec<[u8; 32]>,
                        #[field(body = 1)]
                        extra: bool,
                    }
                ),
                "document sequence cannot coexist with positional fields",
            ),
            (
                quote!(
                    #[body_rule(label = "rule:xchg:document-sequences", fields(words), check = check)]
                    struct Bad {
                        #[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
                        words: Vec<[u8; 32]>,
                    }
                ),
                "document sequence cannot have body_rule",
            ),
        ];
        for (item, expected) in cases {
            assert_eq!(
                expand_checked(envelope_args(), item)
                    .expect_err("sequence declaration refused")
                    .to_string(),
                expected
            );
        }
    }

    #[test]
    /// ´test:unit:byte-map-and-array-exact-declaration-errors´
    fn byte_map_and_array_exact_declaration_errors() {
        let args = envelope_args();
        let cases = [
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; 31], [u8; 32])>,
                    }
                ),
                "document rows field widths disagree with declared cells",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(sets, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows collection must be arrays or maps",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows require a cells clause",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(
                            body,
                            rows(
                                maps,
                                cells(bytes(width = 32), bytes(width = 32)),
                                cells(bytes(width = 32), bytes(width = 32))
                            )
                        )]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows require exactly one cells clause",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32)), sorted))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows have an unexpected extra clause",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps cell requires width",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32, width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps cell requires exactly one width",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32usize), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps width must be unsuffixed",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = WIDTH), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps width must be an unsuffixed integer literal",
            ),
        ];
        for (item, expected) in cases {
            let error = expand_checked(args.clone(), item).expect_err("rejected declaration");
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    /// ´test:unit:misplaced-cells-clause-exact-diagnostic´
    fn misplaced_cells_clause_exact_diagnostic() {
        let item = quote!(
            struct Bad {
                #[field(body, rows(maps, sorted(), cells(bytes(width = 32), bytes(width = 32))))]
                pairs: Vec<([u8; 32], [u8; 32])>,
            }
        );
        let error = expand_checked(envelope_args(), item).expect_err("misplaced cells refused");
        assert_eq!(error.to_string(), "document rows require cells as the second clause");
    }

    #[test]
    /// ´test:unit:byte-map-field-and-placement-errors´
    fn byte_map_field_and_placement_errors() {
        let args = envelope_args();
        let cases = [
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 16 + 16), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps width must be an unsuffixed integer literal",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u16; 32], [u8; 32])>,
                    }
                ),
                "document rows require u8 array elements",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; WIDTH], [u8; 32])>,
                    }
                ),
                "document rows array widths require unsuffixed integer literals",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: std::vec::Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows require Vec<([u8; K], [u8; V])>",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, key = 2, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "envelope body field cannot have a map key",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        first: Vec<([u8; 32], [u8; 32])>,
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        second: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document whole body rows cannot coexist with positional fields",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        limits: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document field name limits is reserved by the declaration",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(reference, bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps cell must be bytes(width = K)",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows require exactly two cells",
            ),
        ];
        for (item, expected) in cases {
            let error = expand_checked(args.clone(), item).expect_err("rejected declaration");
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    /// ´test:unit:byte-map-and-array-callback-errors´
    fn byte_map_and_array_callback_errors() {
        let args = envelope_args();
        let cases = [
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))), body = 0)]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document field cannot combine body and body position",
            ),
            (
                quote!(
                    #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                    struct Bad {
                        #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Maps cannot have body_rule",
            ),
            (
                quote!(
                    struct Bad {
                        #[field(body, rows(arrays, cells(reference, reference)))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows require body_rule",
            ),
            (
                quote!(
                    #[body_rule(label = "rule:identity:common-document-reading", fields(other), check = distinct_first)]
                    struct Bad {
                        #[field(body, rows(arrays, cells(reference, reference)))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document rows body_rule must name the sole rows field",
            ),
            (
                quote!(
                    #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                    struct Bad {
                        #[field(body, rows(arrays, cells(reference, bytes(width = 32))))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Arrays support only two reference cells",
            ),
            (
                quote!(
                    #[body_rule(label = "rule:identity:common-document-reading", fields(pairs), check = distinct_first)]
                    struct Bad {
                        #[field(body, rows(arrays, cells(bytes(width = 32), reference)))]
                        pairs: Vec<([u8; 32], [u8; 32])>,
                    }
                ),
                "document Arrays support only two reference cells",
            ),
        ];
        for (item, expected) in cases {
            let error = expand_checked(args.clone(), item).expect_err("rejected declaration");
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    /// ´test:unit:envelope-seal-calls-follow-admission´
    fn envelope_seal_calls_follow_admission() {
        let tokens = expand_checked(
            quote!(
                owner = "ENVELOPE",
                namespace = ExampleNamespace,
                major = 0,
                cases = CASES,
                schemas = SCHEMAS,
                case_type = ExampleCase,
                operation = ExampleOperation,
                assignment = assignment,
                evidence = EVIDENCE
            ),
            quote!(
                struct ExampleDoc {
                    #[field(body = 0)]
                    active: bool,
                }
            ),
        )
        .expect("one-case expansion")
        .to_string();
        assert!(tokens.contains("offered stamp belongs to the nominal major"));
        assert!(!tokens.contains("pre-v1 declaration offers 0.0.0"));
        assert!(tokens.contains("OFFERED_CASE"));
        assert!(tokens.contains("StampRelation :: SameMajor"));
        let reservation = tokens.find("Publication :: reserve").expect("constructor reserves");
        let pair_seal = tokens.find("assert_declared_pair").expect("constructor asserts pair");
        assert!(reservation < pair_seal);
        let read = tokens.find("pub fn read").expect("reader exists");
        let sealed = tokens[read..].find("Stage :: Sealed").expect("reader reaches sealed stage") + read;
        let stamp_seal = tokens[read..].find("assert_exact_stamp").expect("reader asserts exact stamp") + read;
        assert!(sealed < stamp_seal);
    }

    #[test]
    /// ´test:unit:envelope-generated-names-are-reserved´
    fn envelope_generated_names_are_reserved() {
        for field in ["namespace", "version", "__version"] {
            let field = format_ident!("{field}");
            let result = expand_checked(
                quote!(
                    owner = "ENVELOPE",
                    namespace = ExampleNamespace,
                    major = 0,
                    cases = CASES,
                    schemas = SCHEMAS,
                    case_type = ExampleCase,
                    operation = ExampleOperation,
                    assignment = assignment,
                    evidence = EVIDENCE
                ),
                quote!(struct ExampleDoc { #[field(body = 0)] #field: bool }),
            );
            let error = result.expect_err("generated method or state name must be refused");
            assert!(error.to_string().contains("reserved"), "{error}");
        }
    }

    #[test]
    /// ´test:unit:named-field-conflict´
    fn named_field_conflict() {
        for field in ["name", "__pn_name", "r#name"] {
            let field: syn::Ident = syn::parse_str(field).unwrap();
            let error = expand_checked(
                quote!(
                    owner = "DOMAIN",
                    namespace = ExampleNamespace,
                    major = 1,
                    cases = CASES,
                    schemas = SCHEMAS,
                    case_type = ExampleCase,
                    operation = ExampleOperation,
                    assignment = assignment,
                    evidence = EVIDENCE,
                    name_role = ExampleRole
                ),
                quote!(struct ExampleDoc { #[field(body = 0)] #field: [u8; 32] }),
            )
            .expect_err("named declaration field must not collide with generated names");
            assert!(error.to_string().contains("reserved"), "{error}");
        }
    }
}
