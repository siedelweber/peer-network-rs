//! One fixed stamped envelope over a declared structural body.

use crate::document::{Member, parse_member};
use proc_macro2::{Span, TokenStream};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::{Expr, ExprLit, Fields, ItemStruct, Lit, Meta, Path, Token, Type, parse::Parser};

pub(super) struct Settings {
    pub(super) owner: syn::LitStr,
    pub(super) namespace: Path,
    pub(super) major: u64,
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

fn settings(args: TokenStream) -> syn::Result<Settings> {
    let entries = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args)?;
    let (
        mut owner,
        mut namespace,
        mut major,
        mut cases,
        mut schemas,
        mut case_type,
        mut operation,
        mut assignment,
        mut evidence,
        mut name_role,
    ) = (None, None, None, None, None, None, None, None, None, None);
    for entry in entries {
        let Meta::NameValue(pair) = entry else {
            return Err(syn::Error::new_spanned(entry, "envelope attribute expects named settings"));
        };
        if pair.path.is_ident("owner") {
            let Expr::Lit(ExprLit {
                lit: Lit::Str(value), ..
            }) = &pair.value
            else {
                return Err(syn::Error::new_spanned(
                    &pair.value,
                    "envelope attribute owner must be a string",
                ));
            };
            if owner.replace(value.clone()).is_some() {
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
            let value = path(&pair.value, "setting")?;
            let slot = if name.is_ident("namespace") {
                &mut namespace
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

fn expand_checked(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let settings = settings(args)?;
    let input: ItemStruct = syn::parse2(item)?;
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
    for (index, member) in members.iter().enumerate() {
        if settings.name_role.is_some() && matches!(member.ident.unraw().to_string().as_str(), "name" | "__pn_name") {
            return Err(syn::Error::new_spanned(
                &member.ident,
                format!("envelope field name {} is reserved", member.ident),
            ));
        }
        if member.place
            != u64::try_from(index).map_err(|_| syn::Error::new_spanned(&member.field, "body position exceeds u64"))?
        {
            return Err(syn::Error::new_spanned(
                &member.field,
                "envelope body positions must be contiguous from zero",
            ));
        }
    }
    Ok(crate::document::expand_envelope_checked(settings, input, members))
}

#[cfg(test)]
mod tests {
    use super::expand_checked;
    use quote::{format_ident, quote};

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
        assert!(tokens.contains("pre-v1 declaration offers 0.0.0"));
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
