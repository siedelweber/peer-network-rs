//! One finite structural declaration and its private serde wire.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, ExprLit, Field, Fields, Ident, ItemStruct, Lit, Meta, Path, Token, Type, parse::Parser};

fn generated_local(name: &str) -> Ident {
    Ident::new(name, Span::mixed_site())
}

struct Settings {
    owner: syn::LitStr,
    schema: Path,
    case_type: Type,
    case: Path,
    evidence: Path,
}

fn setting_path(value: &Expr, name: &str) -> syn::Result<Path> {
    if let Expr::Path(path) = value {
        Ok(path.path.clone())
    } else {
        Err(syn::Error::new_spanned(
            value,
            format!("document attribute {name} must be a path"),
        ))
    }
}

fn settings(args: TokenStream) -> syn::Result<Settings> {
    let entries = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args)?;
    let mut owner = None;
    let mut schema = None;
    let mut case_type = None;
    let mut case = None;
    let mut evidence = None;
    let mut repr = None;
    for entry in entries {
        let Meta::NameValue(pair) = entry else {
            return Err(syn::Error::new_spanned(entry, "document attribute expects named settings"));
        };
        if pair.path.is_ident("owner") {
            let Expr::Lit(ExprLit {
                lit: Lit::Str(value), ..
            }) = &pair.value
            else {
                return Err(syn::Error::new_spanned(
                    &pair.value,
                    "document attribute owner must be a string",
                ));
            };
            if owner.replace(value.clone()).is_some() {
                return Err(syn::Error::new_spanned(pair, "document attribute repeats owner"));
            }
        } else if pair.path.is_ident("schema") {
            if schema.replace(setting_path(&pair.value, "schema")?).is_some() {
                return Err(syn::Error::new_spanned(pair, "document attribute repeats schema"));
            }
        } else if pair.path.is_ident("case_type") {
            let path = setting_path(&pair.value, "case_type")?;
            if case_type
                .replace(Type::Path(syn::TypePath {
                    attrs: Vec::new(),
                    qself: None,
                    path,
                }))
                .is_some()
            {
                return Err(syn::Error::new_spanned(pair, "document attribute repeats case_type"));
            }
        } else if pair.path.is_ident("case") {
            if case.replace(setting_path(&pair.value, "case")?).is_some() {
                return Err(syn::Error::new_spanned(pair, "document attribute repeats case"));
            }
        } else if pair.path.is_ident("evidence") {
            if evidence.replace(setting_path(&pair.value, "evidence")?).is_some() {
                return Err(syn::Error::new_spanned(pair, "document attribute repeats evidence"));
            }
        } else if pair.path.is_ident("repr") {
            let path = setting_path(&pair.value, "repr")?;
            if path.is_ident("array") {
                return Err(syn::Error::new_spanned(
                    path,
                    "document attribute repr=array awaits the envelope body",
                ));
            }
            if !path.is_ident("map") {
                return Err(syn::Error::new_spanned(path, "document attribute repr must be array or map"));
            }
            if repr.replace(()).is_some() {
                return Err(syn::Error::new_spanned(pair, "document attribute repeats repr"));
            }
        } else {
            return Err(syn::Error::new_spanned(
                pair.path,
                "document attribute has an unknown setting",
            ));
        }
    }
    repr.ok_or_else(|| syn::Error::new(Span::call_site(), "document attribute requires repr"))?;
    Ok(Settings {
        owner: owner.ok_or_else(|| syn::Error::new(Span::call_site(), "document attribute requires owner"))?,
        schema: schema.ok_or_else(|| syn::Error::new(Span::call_site(), "document attribute requires schema"))?,
        case_type: case_type.ok_or_else(|| syn::Error::new(Span::call_site(), "document attribute requires case_type"))?,
        case: case.ok_or_else(|| syn::Error::new(Span::call_site(), "document attribute requires case"))?,
        evidence: evidence.ok_or_else(|| syn::Error::new(Span::call_site(), "document attribute requires evidence"))?,
    })
}

#[derive(Clone)]
enum Kind {
    Unsigned(u64, u64),
    Boolean,
    Bytes(usize),
    Text(usize),
    Reference,
}

struct Member {
    field: Field,
    ident: Ident,
    kind: Kind,
    place: u64,
}

fn number(value: &Expr, name: &str) -> syn::Result<u64> {
    let Expr::Lit(ExprLit {
        lit: Lit::Int(value), ..
    }) = value
    else {
        return Err(syn::Error::new_spanned(
            value,
            format!("document field {name} must be an unsigned integer"),
        ));
    };
    value.base10_parse()
}

fn field_kind(
    field: &Field,
    reference: bool,
    min: Option<u64>,
    max: Option<u64>,
    width: Option<u64>,
    max_bytes: Option<u64>,
) -> syn::Result<Kind> {
    if let Type::Path(path) = &field.ty {
        if path.path.is_ident("u64") {
            if reference || width.is_some() || max_bytes.is_some() {
                return Err(syn::Error::new_spanned(field, "document field u64 accepts only min and max"));
            }
            let min = min.ok_or_else(|| syn::Error::new_spanned(field, "document field u64 requires min"))?;
            let max = max.ok_or_else(|| syn::Error::new_spanned(field, "document field u64 requires max"))?;
            if min > max {
                return Err(syn::Error::new_spanned(field, "document field min exceeds max"));
            }
            return Ok(Kind::Unsigned(min, max));
        }
        if path.path.is_ident("bool") && !reference && min.is_none() && max.is_none() && width.is_none() && max_bytes.is_none() {
            return Ok(Kind::Boolean);
        }
        if path.path.is_ident("String") && !reference && min.is_none() && max.is_none() && width.is_none() {
            return Ok(Kind::Text(
                usize::try_from(
                    max_bytes.ok_or_else(|| syn::Error::new_spanned(field, "document field String requires max_bytes"))?,
                )
                .map_err(|_| syn::Error::new_spanned(field, "document field max_bytes exceeds usize"))?,
            ));
        }
    }
    if let Type::Array(array) = &field.ty {
        let Type::Path(element) = array.elem.as_ref() else {
            return Err(syn::Error::new_spanned(field, "document field supports byte arrays only"));
        };
        if !element.path.is_ident("u8") || min.is_some() || max.is_some() || max_bytes.is_some() {
            return Err(syn::Error::new_spanned(field, "document field supports byte arrays only"));
        }
        let size = usize::try_from(number(&array.len, "array size")?)
            .map_err(|_| syn::Error::new_spanned(field, "document field array size exceeds usize"))?;
        if reference {
            if size != 32 || width.is_some() {
                return Err(syn::Error::new_spanned(field, "document field reference requires [u8; 32]"));
            }
            return Ok(Kind::Reference);
        }
        if width.is_some_and(|declared| usize::try_from(declared).ok() != Some(size)) {
            return Err(syn::Error::new_spanned(
                field,
                "document field byte width disagrees with array size",
            ));
        }
        return Ok(Kind::Bytes(size));
    }
    Err(syn::Error::new_spanned(
        field,
        "document field has an unsupported type or annotation",
    ))
}

fn parse_member(mut field: Field) -> syn::Result<Member> {
    if !matches!(field.vis, syn::Visibility::Inherited) {
        return Err(syn::Error::new_spanned(&field.vis, "document fields must be private"));
    }
    let ident = field
        .ident
        .clone()
        .ok_or_else(|| syn::Error::new_spanned(&field, "document attribute requires named fields"))?;
    if matches!(
        ident.unraw().to_string().as_str(),
        "case" | "limits" | "try_new" | "read" | "bytes" | "__case" | "__publication" | "__limits"
    ) {
        return Err(syn::Error::new_spanned(
            &ident,
            format!("document field name {ident} is reserved by the declaration"),
        ));
    }
    let mut annotation = None;
    let mut repeated_annotation = false;
    field.attrs.retain(|attr| {
        if attr.path().is_ident("field") {
            if annotation.replace(attr.clone()).is_some() {
                repeated_annotation = true;
            }
            false
        } else {
            true
        }
    });
    if repeated_annotation {
        return Err(syn::Error::new_spanned(&field, "document field repeats #[field(...)]"));
    }
    let attr = annotation.ok_or_else(|| syn::Error::new_spanned(&field, "document field requires #[field(...)]"))?;
    if field
        .attrs
        .iter()
        .any(|attr| attr.path().is_ident("serde") || attr.path().is_ident("cfg") || attr.path().is_ident("cfg_attr"))
    {
        return Err(syn::Error::new_spanned(
            &field,
            "document field cannot use serde or cfg customization",
        ));
    }
    if let Some(attr) = field.attrs.iter().find(|attr| !attr.path().is_ident("doc")) {
        return Err(syn::Error::new_spanned(
            attr,
            "document field attribute is not preserved by the declaration",
        ));
    }
    let entries = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let (mut key, mut body, mut min, mut max, mut width, mut max_bytes) = (None, None, None, None, None, None);
    let mut reference = false;
    for entry in entries {
        match entry {
            Meta::Path(path) if path.is_ident("reference") => {
                if reference {
                    return Err(syn::Error::new_spanned(path, "document field repeats reference"));
                }
                reference = true;
            }
            Meta::NameValue(pair) => {
                let slot = if pair.path.is_ident("key") {
                    &mut key
                } else if pair.path.is_ident("body") {
                    &mut body
                } else if pair.path.is_ident("min") {
                    &mut min
                } else if pair.path.is_ident("max") {
                    &mut max
                } else if pair.path.is_ident("width") {
                    &mut width
                } else if pair.path.is_ident("max_bytes") {
                    &mut max_bytes
                } else {
                    return Err(syn::Error::new_spanned(pair.path, "document field has an unknown setting"));
                };
                if slot.replace(number(&pair.value, "setting")?).is_some() {
                    return Err(syn::Error::new_spanned(pair, "document field repeats a setting"));
                }
            }
            other => return Err(syn::Error::new_spanned(other, "document field has an unsupported setting")),
        }
    }
    if body.is_some() {
        return Err(syn::Error::new_spanned(
            &field,
            "document map field cannot have a body position",
        ));
    }
    let place = key.ok_or_else(|| syn::Error::new_spanned(&field, "document map field requires key"))?;
    let kind = field_kind(&field, reference, min, max, width, max_bytes)?;
    Ok(Member {
        field,
        ident,
        kind,
        place,
    })
}

struct Rule {
    label: syn::LitStr,
    fields: Vec<Ident>,
    check: Path,
}

fn parse_rule(attr: &Attribute) -> syn::Result<Rule> {
    let entries = attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let (mut label, mut fields, mut check) = (None, None, None);
    for entry in entries {
        match entry {
            Meta::NameValue(pair) if pair.path.is_ident("label") => {
                let Expr::Lit(ExprLit {
                    lit: Lit::Str(value), ..
                }) = &pair.value
                else {
                    return Err(syn::Error::new_spanned(pair, "document body_rule label must be a string"));
                };
                if label.replace(value.clone()).is_some() {
                    return Err(syn::Error::new_spanned(pair, "document body_rule repeats label"));
                }
            }
            Meta::NameValue(pair) if pair.path.is_ident("check") => {
                if check.replace(setting_path(&pair.value, "body_rule check")?).is_some() {
                    return Err(syn::Error::new_spanned(pair, "document body_rule repeats check"));
                }
            }
            Meta::List(list) if list.path.is_ident("fields") => {
                let entries = list.parse_args_with(Punctuated::<Ident, Token![,]>::parse_terminated)?;
                if fields.replace(entries.into_iter().collect()).is_some() {
                    return Err(syn::Error::new_spanned(list, "document body_rule repeats fields"));
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    other,
                    "document body_rule has an unsupported setting",
                ));
            }
        }
    }
    Ok(Rule {
        label: label.ok_or_else(|| syn::Error::new_spanned(attr, "document body_rule requires label"))?,
        fields: fields.ok_or_else(|| syn::Error::new_spanned(attr, "document body_rule requires fields"))?,
        check: check.ok_or_else(|| syn::Error::new_spanned(attr, "document body_rule requires check"))?,
    })
}

fn kind_tokens(kind: &Kind) -> TokenStream {
    match kind {
        Kind::Unsigned(min, max) => quote!(::pn_document::__private::FieldKind::Unsigned { min: #min, max: #max }),
        Kind::Boolean => quote!(::pn_document::__private::FieldKind::Boolean),
        Kind::Bytes(width) => quote!(::pn_document::__private::FieldKind::Bytes { width: #width }),
        Kind::Text(max_bytes) => quote!(::pn_document::__private::FieldKind::Text { max_bytes: #max_bytes }),
        Kind::Reference => quote!(::pn_document::__private::FieldKind::Reference),
    }
}

fn value_tokens(kind: &Kind, source: &TokenStream) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) => quote!(::pn_document::FieldValue::Unsigned(#source)),
        Kind::Boolean => quote!(::pn_document::FieldValue::Boolean(#source)),
        Kind::Bytes(_) => quote!(::pn_document::FieldValue::Bytes(&#source)),
        Kind::Text(_) => quote!(::pn_document::FieldValue::Text(&#source)),
        Kind::Reference => quote!(::pn_document::FieldValue::Reference(&#source)),
    }
}

fn contribution_tokens(kind: &Kind, source: &TokenStream) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) => quote!(::pn_document::__private::ScalarContribution::Unsigned(#source)),
        Kind::Boolean => quote!(::pn_document::__private::ScalarContribution::Boolean),
        Kind::Bytes(width) => quote!(::pn_document::__private::ScalarContribution::Bytes(#width)),
        Kind::Text(_) => quote!(::pn_document::__private::ScalarContribution::Text(#source.len())),
        Kind::Reference => quote!(::pn_document::__private::ScalarContribution::Reference),
    }
}

pub(crate) fn expand(args: TokenStream, item: TokenStream) -> TokenStream {
    match expand_checked(args, item) {
        Ok(tokens) => tokens,
        Err(error) => error.to_compile_error(),
    }
}

// Justified: token preparation keeps one checked field and rule table for the separate descriptor, constructor, reader, and publication emitters.
#[allow(clippy::too_many_lines)]
fn expand_checked(args: TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let settings = settings(args)?;
    let mut input: ItemStruct = syn::parse2(item)?;
    if !input.generics.params.is_empty() || input.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &input.generics,
            "document attribute does not support generics or lifetimes",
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
            "document attribute cannot use derives, serde or cfg customization",
        ));
    }
    let mut rules = Vec::new();
    input.attrs.retain(|attr| {
        if attr.path().is_ident("body_rule") {
            rules.push(attr.clone());
            false
        } else {
            true
        }
    });
    let rules = rules.iter().map(parse_rule).collect::<syn::Result<Vec<_>>>()?;
    let Fields::Named(named) = &mut input.fields else {
        return Err(syn::Error::new_spanned(
            &input,
            "document attribute requires a named-field struct",
        ));
    };
    let members = named
        .named
        .iter()
        .cloned()
        .map(parse_member)
        .collect::<syn::Result<Vec<_>>>()?;
    if members.is_empty() {
        return Err(syn::Error::new_spanned(
            &input,
            "document attribute requires at least one field",
        ));
    }
    let mut prior = None;
    for member in &members {
        if prior.is_some_and(|key| member.place <= key) {
            return Err(syn::Error::new_spanned(
                &member.field,
                "document map keys must increase in canonical order",
            ));
        }
        prior = Some(member.place);
    }
    let fields = members.iter().map(|member| member.field.clone()).collect::<Vec<_>>();
    named.named = fields.into_iter().collect();
    let name = &input.ident;
    let wire_name = name
        .to_string()
        .chars()
        .enumerate()
        .fold(String::new(), |mut output, (index, letter)| {
            if letter.is_uppercase() {
                if index != 0 {
                    output.push('_');
                }
                output.extend(letter.to_lowercase());
            } else {
                output.push(letter);
            }
            output
        });
    let wire = format_ident!("__{}_wire", wire_name);
    let accounting = format_ident!("__{}_accounting_layout", wire_name);
    let binding_name = wire_name.to_uppercase();
    let schema_binding = format_ident!("__{}_SCHEMA_BINDING", binding_name, span = Span::mixed_site());
    let evidence_binding = format_ident!("__{}_EVIDENCE_BINDING", binding_name, span = Span::mixed_site());
    let case_binding = format_ident!("__{}_CASE_BINDING", binding_name, span = Span::mixed_site());
    let rule_bindings = rules
        .iter()
        .enumerate()
        .map(|(index, rule)| {
            let binding = format_ident!("__{}_RULE_BINDING_{}", binding_name, index, span = Span::mixed_site());
            (binding, &rule.check)
        })
        .collect::<Vec<_>>();
    let layout = format_ident!("LAYOUT");
    let binding = format_ident!("BINDING");
    let child_names = (0..members.len())
        .map(|index| format_ident!("child_{}", index))
        .collect::<Vec<_>>();
    let identifiers = members.iter().map(|member| &member.ident).collect::<Vec<_>>();
    let value_names = members
        .iter()
        .map(|member| format_ident!("__value_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let argument_names = members
        .iter()
        .map(|member| format_ident!("__argument_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let field_types = members.iter().map(|member| &member.field.ty).collect::<Vec<_>>();
    let places = members.iter().map(|member| member.place).collect::<Vec<_>>();
    let kind_tokens = members.iter().map(|member| kind_tokens(&member.kind)).collect::<Vec<_>>();
    let place_tokens = places
        .iter()
        .map(|place| quote!(::pn_document::__private::FieldPlace::Key(#place)))
        .collect::<Vec<_>>();
    let key_tokens = places
        .iter()
        .map(|place| quote!(::pn_document::__private::pn_cbor_serde::Key::Unsigned(#place)))
        .collect::<Vec<_>>();
    let repr_tokens = quote!(Map);
    let case_type = &settings.case_type;
    let case = &settings.case;
    let owner = &settings.owner;
    let schema = &settings.schema;
    let evidence_path = &settings.evidence;
    let accepted = generated_local("__accepted");
    let contributions = generated_local("__contributions");
    let evidence = generated_local("__evidence");
    let fields = generated_local("__fields");
    let ledger = generated_local("__ledger");
    let plan = generated_local("__plan");
    let result = generated_local("__result");
    let root = generated_local("__root");
    let typed = generated_local("__typed");
    let usage = generated_local("__usage");
    let values = generated_local("__values");
    let view = generated_local("__view");
    let work = generated_local("__work");
    let values_constructor = members
        .iter()
        .zip(&argument_names)
        .map(|(member, argument)| value_tokens(&member.kind, &quote!(#argument)))
        .collect::<Vec<_>>();
    let constructor_contributions = members
        .iter()
        .zip(&argument_names)
        .map(|(member, argument)| {
            let key = member.place;
            let value = contribution_tokens(&member.kind, &quote!(#argument));
            quote!(::pn_document::__private::MapContribution { key: #key, value: #value })
        })
        .collect::<Vec<_>>();
    let validations = kind_tokens
        .iter()
        .zip(&value_names)
        .enumerate()
        .map(|(index, (kind, value))| {
            quote! {
                #work.charge_field(1)?;
                ::pn_document::__private::validate_field(#value, #kind, #index, ::core::option::Option::None)?;
            }
        })
        .collect::<Vec<_>>();
    let rule_specs = rules
        .iter()
        .map(|rule| {
            let label = &rule.label;
            let indices = rule
                .fields
                .iter()
                .map(|ident| {
                    identifiers
                        .iter()
                        .position(|candidate| *candidate == ident)
                        .ok_or_else(|| syn::Error::new_spanned(ident, "document body_rule names no field"))
                })
                .collect::<syn::Result<Vec<_>>>()?;
            Ok(quote!(::pn_document::BodyRule { label: #label, fields: &[#(#indices),*] }))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let rule_calls = |offset: TokenStream| -> syn::Result<Vec<TokenStream>> {
        rules.iter().enumerate().map(|(index, rule)| {
        let check = &rule_bindings[index].0;
        let values = rule.fields.iter().map(|ident| {
            if identifiers.contains(&ident) { Ok(format_ident!("__value_{}", ident, span = Span::mixed_site())) }
            else { Err(syn::Error::new_spanned(ident, "document body_rule names no field")) }
        }).collect::<syn::Result<Vec<_>>>()?;
        Ok(quote! {
            let #accepted = #check(&[#(#values),*], &mut #work)
                .map_err(|cause| ::pn_document::FieldError::Predicate { rule: #index, cause })?;
            if !#accepted { return ::core::result::Result::Err(::pn_document::FieldError::Rule(::pn_document::RuleCause { rule: #index, offset: #offset }).into()); }
        })
    }).collect::<syn::Result<Vec<_>>>()
    };
    let rule_calls_construct = rule_calls(quote!(::core::option::Option::None))?;
    let rule_calls_read = rule_calls(quote!(::core::option::Option::None))?;
    let child_profiles = members.iter().map(|member| match member.kind {
        Kind::Unsigned(_, _) => quote!(<u64 as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Boolean => quote!(<bool as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Text(_) => quote!(<String as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Bytes(_) => quote!(<::pn_document::__private::BytesWire<&'static [u8]> as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Reference => quote!(<::pn_document::__private::pn_cbor_serde::Ref<[u8; 32]> as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE),
    }).collect::<Vec<_>>();
    let wire_types = members
        .iter()
        .map(|member| match member.kind {
            Kind::Unsigned(_, _) => quote!(&'a u64),
            Kind::Boolean => quote!(&'a bool),
            Kind::Text(_) => quote!(&'a str),
            Kind::Bytes(_) => quote!(::pn_document::__private::BytesWire<&'a [u8]>),
            Kind::Reference => quote!(::pn_document::__private::pn_cbor_serde::Ref<[u8; 32]>),
        })
        .collect::<Vec<_>>();
    let wire_values = members
        .iter()
        .map(|member| {
            let ident = &member.ident;
            match member.kind {
                Kind::Unsigned(_, _) | Kind::Boolean => quote!(&self.#ident),
                Kind::Text(_) => quote!(self.#ident.as_str()),
                Kind::Bytes(_) => quote!(::pn_document::__private::BytesWire(self.#ident.as_slice())),
                Kind::Reference => quote!(::pn_document::__private::pn_cbor_serde::Ref::from_word(self.#ident)),
            }
        })
        .collect::<Vec<_>>();
    let typed_lengths = members
        .iter()
        .zip(&argument_names)
        .filter(|(member, _)| matches!(member.kind, Kind::Text(_)))
        .map(|(_, argument)| {
            quote! { #typed = #typed.checked_add(#argument.len()).unwrap_or_else(|| ::core::unreachable!("held fields and accounting layout fit address space")); }
        })
        .collect::<Vec<_>>();
    let typed_lengths_read = members
        .iter()
        .filter(|member| matches!(member.kind, Kind::Text(_)))
        .map(|member| {
        let value = format_ident!("__borrow_{}", member.ident, span = Span::mixed_site());
            quote! { #typed = #typed.checked_add(#value.len()).unwrap_or_else(|| ::core::unreachable!("held fields and accounting layout fit address space")); }
        })
        .collect::<Vec<_>>();
    let getters = members
        .iter()
        .map(|member| {
            let ident = &member.ident;
            let docs = member.field.attrs.iter().filter(|attr| attr.path().is_ident("doc"));
            let method = match member.kind {
                Kind::Unsigned(_, _) => quote! { pub fn #ident(&self) -> u64 { self.#ident } },
                Kind::Boolean => quote! { pub fn #ident(&self) -> bool { self.#ident } },
                Kind::Text(_) => quote! { pub fn #ident(&self) -> &str { &self.#ident } },
                Kind::Bytes(_) => {
                    let ty = &member.field.ty;
                    quote! { pub fn #ident(&self) -> &#ty { &self.#ident } }
                }
                Kind::Reference => quote! { pub fn #ident(&self) -> &[u8; 32] { &self.#ident } },
            };
            quote! { #(#docs)*
            /// Return this immutable declared field without publication work.
            #method }
        })
        .collect::<Vec<_>>();
    let fields_debug = identifiers
        .iter()
        .map(|ident| quote! { .field(::core::stringify!(#ident), &self.#ident) })
        .collect::<Vec<_>>();
    let field_equals = identifiers
        .iter()
        .map(|ident| quote! { self.#ident == other.#ident })
        .collect::<Vec<_>>();
    let (read, materialize) = read_tokens(&members);
    let attrs = &input.attrs;
    let vis = &input.vis;
    let repr_layout = quote!(::pn_document::__private::pn_cbor_serde::Layout::Struct(&[#(::pn_document::__private::pn_cbor_serde::Member::new(::core::stringify!(#identifiers), #key_tokens, #child_names)),*]));
    let context = EmitContext {
        vis: quote!(#vis),
        name: quote!(#name),
        case_type: quote!(#case_type),
        schema: quote!(#schema_binding),
        schema_source: quote!(#schema),
        evidence_path: quote!(#evidence_binding),
        evidence_source: quote!(#evidence_path),
        accounting: quote!(#accounting),
        wire: quote!(#wire),
        layout: quote!(#layout),
        repr_layout: quote!(#repr_layout),
        binding: quote!(#binding),
        repr_tokens: quote!(#repr_tokens),
        owner: quote!(#owner),
        evidence: quote!(#evidence),
        case: quote!(#case_binding),
        case_source: quote!(#case),
        values: quote!(#values),
        work: quote!(#work),
        typed: quote!(#typed),
        contributions: quote!(#contributions),
        plan: quote!(#plan),
        usage: quote!(#usage),
        view: quote!(#view),
        root: quote!(#root),
        read: quote!(#read),
        fields: quote!(#fields),
        ledger: quote!(#ledger),
        materialize: quote!(#materialize),
        result: quote!(#result),
        attrs: attrs.iter().map(|item| quote!(#item)).collect(),
        identifiers: identifiers.iter().map(|item| quote!(#item)).collect(),
        types: field_types.iter().map(|item| quote!(#item)).collect(),
        child_names: child_names.iter().map(|item| quote!(#item)).collect(),
        child_profiles: child_profiles.iter().map(|item| quote!(#item)).collect(),
        place_tokens: place_tokens.iter().map(|item| quote!(#item)).collect(),
        kind_tokens: kind_tokens.iter().map(|item| quote!(#item)).collect(),
        rule_specs: rule_specs.iter().map(|item| quote!(#item)).collect(),
        rule_bindings: rule_bindings
            .iter()
            .map(|(binding, source)| {
                quote! {
                    const #binding: for<'a> fn(&[::pn_document::FieldValue<'a>], &mut ::pn_document::PredicateWork)
                        -> ::core::result::Result<bool, ::pn_document::PredicateFailure> = #source;
                }
            })
            .collect(),
        wire_types: wire_types.iter().map(|item| quote!(#item)).collect(),
        fields_debug: fields_debug.iter().map(|item| quote!(#item)).collect(),
        field_equals: field_equals.iter().map(|item| quote!(#item)).collect(),
        value_names: value_names.iter().map(|item| quote!(#item)).collect(),
        argument_names: argument_names.iter().map(|item| quote!(#item)).collect(),
        values_constructor: values_constructor.iter().map(|item| quote!(#item)).collect(),
        validations: validations.iter().map(|item| quote!(#item)).collect(),
        rule_calls_construct: rule_calls_construct.iter().map(|item| quote!(#item)).collect(),
        typed_lengths: typed_lengths.iter().map(|item| quote!(#item)).collect(),
        constructor_contributions: constructor_contributions.iter().map(|item| quote!(#item)).collect(),
        rule_calls_read: rule_calls_read.iter().map(|item| quote!(#item)).collect(),
        typed_lengths_read: typed_lengths_read.iter().map(|item| quote!(#item)).collect(),
        getters: getters.iter().map(|item| quote!(#item)).collect(),
        wire_values: wire_values.iter().map(|item| quote!(#item)).collect(),
    };
    let descriptor = emit_descriptor(&context);
    let constructor = emit_constructor(&context);
    let reading = emit_reading(&context);
    let publication = emit_publication(&context);
    Ok(quote! { #descriptor #constructor #reading #publication })
}

struct EmitContext {
    vis: TokenStream,
    name: TokenStream,
    case_type: TokenStream,
    schema: TokenStream,
    schema_source: TokenStream,
    evidence_path: TokenStream,
    evidence_source: TokenStream,
    accounting: TokenStream,
    wire: TokenStream,
    layout: TokenStream,
    repr_layout: TokenStream,
    binding: TokenStream,
    repr_tokens: TokenStream,
    owner: TokenStream,
    evidence: TokenStream,
    case: TokenStream,
    case_source: TokenStream,
    values: TokenStream,
    work: TokenStream,
    typed: TokenStream,
    contributions: TokenStream,
    plan: TokenStream,
    usage: TokenStream,
    view: TokenStream,
    root: TokenStream,
    read: TokenStream,
    fields: TokenStream,
    ledger: TokenStream,
    materialize: TokenStream,
    result: TokenStream,
    attrs: Vec<TokenStream>,
    identifiers: Vec<TokenStream>,
    types: Vec<TokenStream>,
    child_names: Vec<TokenStream>,
    child_profiles: Vec<TokenStream>,
    place_tokens: Vec<TokenStream>,
    kind_tokens: Vec<TokenStream>,
    rule_specs: Vec<TokenStream>,
    rule_bindings: Vec<TokenStream>,
    wire_types: Vec<TokenStream>,
    fields_debug: Vec<TokenStream>,
    field_equals: Vec<TokenStream>,
    value_names: Vec<TokenStream>,
    argument_names: Vec<TokenStream>,
    values_constructor: Vec<TokenStream>,
    validations: Vec<TokenStream>,
    rule_calls_construct: Vec<TokenStream>,
    typed_lengths: Vec<TokenStream>,
    constructor_contributions: Vec<TokenStream>,
    rule_calls_read: Vec<TokenStream>,
    typed_lengths_read: Vec<TokenStream>,
    getters: Vec<TokenStream>,
    wire_values: Vec<TokenStream>,
}

fn emit_descriptor(context: &EmitContext) -> TokenStream {
    let attrs = &context.attrs;
    let vis = &context.vis;
    let name = &context.name;
    let identifiers = &context.identifiers;
    let field_types = &context.types;
    let case_type = &context.case_type;
    let schema = &context.schema;
    let schema_source = &context.schema_source;
    let evidence_path = &context.evidence_path;
    let evidence_source = &context.evidence_source;
    let case = &context.case;
    let case_source = &context.case_source;
    let accounting = &context.accounting;
    let wire = &context.wire;
    let child_names = &context.child_names;
    let child_profiles = &context.child_profiles;
    let layout = &context.layout;
    let repr_layout = &context.repr_layout;
    let binding = &context.binding;
    let place_tokens = &context.place_tokens;
    let kind_tokens = &context.kind_tokens;
    let rule_specs = &context.rule_specs;
    let rule_bindings = &context.rule_bindings;
    let repr_tokens = &context.repr_tokens;
    let wire_types = &context.wire_types;
    let fields_debug = &context.fields_debug;
    let field_equals = &context.field_equals;
    quote! {
        #(#attrs)*
        /// A sealed one-case structural document with an immutable retained publication outcome.
        #vis struct #name { #(#identifiers: #field_types,)* __case: #case_type, __publication: ::pn_document::__private::Publication, #[cfg(debug_assertions)] __limits: ::pn_document::InstanceLimits }

        // Type-check both fixed evidence paths in every profile without loading their values.
        const #schema: fn() -> ::core::result::Result<&'static ::pn_document::__private::pn_cddl_serde::Schema, ::pn_document::__private::SchemaEvidenceError> = #schema_source;
        const #evidence_path: ::pn_document::internal::limits::ReadLimits = #evidence_source;
        const #case: #case_type = #case_source;
        #(#rule_bindings)*
        const _: () = { let _ = #schema; let _ = #evidence_path; };

        type #accounting = (#(#field_types,)* #case_type, ::pn_document::__private::Publication);

        mod #wire {
            #(
                fn #child_names() -> ::pn_document::__private::pn_cbor_serde::Profile { #child_profiles }
            )*
            pub(super) static #layout: ::pn_document::__private::pn_cbor_serde::Layout = #repr_layout;
            #[cfg(debug_assertions)]
            pub(super) static #binding: ::pn_document::__private::BindingSpec = ::pn_document::__private::BindingSpec {
                fields: &[#(::pn_document::__private::FieldSpec { place: #place_tokens, kind: #kind_tokens }),*],
                rules: &[#(#rule_specs),*],
                repr: ::pn_document::__private::pn_cbor_serde::Repr::#repr_tokens,
            };
            #[cfg(debug_assertions)]
            pub(super) static EVIDENCE_CELL: ::pn_document::__private::EvidenceCell = ::pn_document::__private::EvidenceCell::new();
            #[derive(::pn_document::__private::serde::Serialize)]
            #[serde(crate = "::pn_document::__private::serde")]
            pub(super) struct Wire<'a> { #(pub(super) #identifiers: #wire_types,)* }
            impl ::pn_document::__private::pn_cbor_serde::CodecProfile for Wire<'_> {
                const PROFILE: ::pn_document::__private::pn_cbor_serde::Profile = match ::pn_document::__private::pn_cbor_serde::Profile::declared(
                    ::pn_document::__private::pn_cbor_serde::Mode::Canonical,
                    ::pn_document::__private::pn_cbor_serde::Repr::#repr_tokens,
                    ::pn_document::__private::pn_cbor_serde::NonePolicy::Explicit,
                    &#layout,
                ) {
                    ::core::option::Option::Some(profile) => profile,
                    ::core::option::Option::None => ::core::panic!("document generated profile disagrees with its descriptor"),
                };
            }
        }

        impl ::std::fmt::Debug for #name {
            fn fmt(&self, out: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                out.debug_struct(::core::stringify!(#name)).field("case", &self.__case) #(#fields_debug)* .finish()
            }
        }
        impl ::std::cmp::PartialEq for #name {
            fn eq(&self, other: &Self) -> bool { self.__case == other.__case #(&& #field_equals)* }
        }
        impl ::std::cmp::Eq for #name {}

    }
}

fn emit_constructor(context: &EmitContext) -> TokenStream {
    let name = &context.name;
    let owner = &context.owner;
    let case_type = &context.case_type;
    let identifiers = &context.identifiers;
    let field_types = &context.types;
    let evidence = &context.evidence;
    let schema = &context.schema;
    let evidence_path = &context.evidence_path;
    let wire = &context.wire;
    let binding = &context.binding;
    let case = &context.case;
    let value_names = &context.value_names;
    let argument_names = &context.argument_names;
    let values_constructor = &context.values_constructor;
    let values = &context.values;
    let work = &context.work;
    let validations = &context.validations;
    let rule_calls_construct = &context.rule_calls_construct;
    let typed = &context.typed;
    let accounting = &context.accounting;
    let typed_lengths = &context.typed_lengths;
    let contributions = &context.contributions;
    let constructor_contributions = &context.constructor_contributions;
    let plan = &context.plan;
    quote! {
        impl #name {
            /// Validate fields and predicates, reserve publication storage, and seal one offered case.
            ///
            /// # Errors
            ///
            /// Returns a case, field, predicate, or resource refusal before sealing.
            #[::pn_document::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::try_new")), ret)]
            pub fn try_new(case: #case_type, #(#argument_names: #field_types,)* limits: ::pn_document::InstanceLimits) -> ::core::result::Result<Self, ::pn_document::ConstructError> {
                #[cfg(debug_assertions)] {
                    let #evidence = ::pn_document::__private::EvidenceSpec { schema: #schema, limits: #evidence_path };
                    ::pn_document::__private::assert_fixed_binding(&#wire::#binding, &<#wire::Wire<'_> as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE, &#evidence, &#wire::EVIDENCE_CELL);
                }
                if case != #case { return ::core::result::Result::Err(::pn_document::ConstructError::CaseMismatch { selected: 0 }); }
                #(let #value_names = #values_constructor;)*
                let #values = [#(#value_names),*];
                let mut #work = ::pn_document::PredicateWork::new(limits.validation_work, limits.depth);
                #(#validations)*
                #(#rule_calls_construct)*
                let mut #typed = ::std::mem::size_of::<#accounting>();
                #(#typed_lengths)*
                let #contributions = [#(#constructor_contributions),*];
                let #plan = ::pn_document::__private::PublicationPlan::derive(&#contributions, #typed, &limits)?;
                let __publication = ::pn_document::__private::Publication::reserve(#plan)?;
                ::core::result::Result::Ok(Self { #(#identifiers: #argument_names,)* __case: case, __publication, #[cfg(debug_assertions)] __limits: limits })
            }

        }
    }
}

fn emit_reading(context: &EmitContext) -> TokenStream {
    let name = &context.name;
    let case_type = &context.case_type;
    let owner = &context.owner;
    let evidence = &context.evidence;
    let schema = &context.schema;
    let evidence_path = &context.evidence_path;
    let wire = &context.wire;
    let binding = &context.binding;
    let usage = &context.usage;
    let view = &context.view;
    let root = &context.root;
    let work = &context.work;
    let read = &context.read;
    let rule_calls_read = &context.rule_calls_read;
    let typed = &context.typed;
    let accounting = &context.accounting;
    let typed_lengths_read = &context.typed_lengths_read;
    let fields = &context.fields;
    let ledger = &context.ledger;
    let materialize = &context.materialize;
    let identifiers = &context.identifiers;
    let case = &context.case;
    let argument_names = &context.argument_names;
    let getters = &context.getters;
    quote! {
        impl #name {
            /// Validate complete canonical bytes, their declared fields and predicates, then retain them.
            ///
            /// # Errors
            ///
            /// Returns a canonical, field, predicate, or resource refusal before sealing.
            #[::pn_document::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::read")), ret)]
            pub fn read(bytes: &[u8], limits: ::pn_document::InstanceLimits) -> ::core::result::Result<Self, ::pn_document::StructuralReadError> {
                #[cfg(debug_assertions)] {
                    let #evidence = ::pn_document::__private::EvidenceSpec { schema: #schema, limits: #evidence_path };
                    ::pn_document::__private::assert_fixed_binding(&#wire::#binding, &<#wire::Wire<'_> as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE, &#evidence, &#wire::EVIDENCE_CELL);
                }
                if bytes.len() > limits.input_bytes { return ::core::result::Result::Err(::pn_document::ResourceFailure::Limit.into()); }
                let mut #usage = ::pn_document::__private::pn_cbor_serde::decode::CanonicalUsage::default();
                let #view = ::pn_document::__private::pn_cbor_serde::decode::view::validate_view(bytes, limits.canonical_allocation_bytes, &mut #usage)
                    .map_err(::pn_document::StructuralReadError::Canonical)?;
                // Complete canonical validation has already established the one root cursor.
                let #root = #view.root().unwrap_or_else(|_| ::core::unreachable!("validated complete input has one root"));
                let mut #work = ::pn_document::PredicateWork::new(limits.validation_work, limits.depth);
                #read
                #(#rule_calls_read)*
                #[cfg(debug_assertions)] {
                    ::pn_document::__private::assert_fixed_membership(bytes, &limits, &#wire::EVIDENCE_CELL);
                }
                let mut #typed = ::std::mem::size_of::<#accounting>();
                #(#typed_lengths_read)*
                let (__publication, #fields) = ::pn_document::__private::Publication::retained_with(bytes, #typed, &limits, |#ledger| {
                    ::core::result::Result::Ok(#materialize)
                })?;
                let (#(#argument_names,)*) = #fields;
                ::core::result::Result::Ok(Self { #(#identifiers: #argument_names,)* __case: #case, __publication, #[cfg(debug_assertions)] __limits: limits })
            }

            /// Return the sole declared case.
            pub fn case(&self) -> #case_type { self.__case }
            #(#getters)*

        }
    }
}

fn emit_publication(context: &EmitContext) -> TokenStream {
    let name = &context.name;
    let owner = &context.owner;
    let result = &context.result;
    let wire = &context.wire;
    let identifiers = &context.identifiers;
    let wire_values = &context.wire_values;
    quote! {
        impl #name {
            /// Return the retained complete bytes, writing at most once for a constructed value.
            ///
            /// # Panics
            /// A defect of the fixed generated writer or a poisoned one-shot latch can panic.
            #[::pn_document::__private::tracing::instrument(name = "rule:observe:spans", skip(self), fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::bytes")), ret)]
            pub fn bytes(&self) -> ::pn_document::ByteLease {
                let #result = self.__publication.bytes(|output, scratch, limits| {
                    let wire = #wire::Wire { #(#identifiers: #wire_values,)* };
                    let written = ::pn_document::__private::pn_cbor_serde::to_slice(&wire, &<#wire::Wire<'_> as ::pn_document::__private::pn_cbor_serde::CodecProfile>::PROFILE, output, scratch, limits)?;
                    #[cfg(debug_assertions)] {
                        if let ::core::option::Option::Some(complete) = output.get(..written) {
                            ::pn_document::__private::assert_fixed_membership(complete, &self.__limits, &#wire::EVIDENCE_CELL);
                        }
                    }
                    ::core::result::Result::Ok(written)
                });
                // The generated wire has only validated immutable fields, an admitted map profile,
                // and exact output/frame/work reservations made before the Doc escaped. No
                // caller serializer can reach this arm; an error is a defect of this expansion.
                match #result {
                    ::core::result::Result::Ok(lease) => lease,
                    ::core::result::Result::Err(::pn_document::__private::PublicationWriteError::Reservation { present }) => {
                        // (´[PEERNETWORK-inv:xchg:document-budget]´) Construction installed the reservation before escape.
                        ::core::debug_assert!(::pn_document::__private::reservation_present(present), "inv:xchg:document-budget: reservation present");
                        ::core::unreachable!("a generated document has its pre-seal reservation on first demand in the declaring module's discipline");
                    },
                    ::core::result::Result::Err(::pn_document::__private::PublicationWriteError::Writer { succeeded }) => {
                        // (´[PEERNETWORK-inv:xchg:document-budget]´) The admitted fixed wire and profile cannot refuse.
                        ::core::debug_assert!(::pn_document::__private::writer_succeeded(succeeded), "inv:xchg:document-budget: writer succeeded");
                        ::core::unreachable!("the admitted generated writer has no refusing event or exhausted resource in the declaring module's discipline");
                    },
                    ::core::result::Result::Err(::pn_document::__private::PublicationWriteError::Extent { written, expected, length, frames, expected_frames }) => {
                        // (´[PEERNETWORK-inv:xchg:document-budget]´) Exact derived extent and retained storage agree.
                        ::core::debug_assert!(::pn_document::__private::complete_extent(written, expected, length, frames, expected_frames), "inv:xchg:document-budget: complete extent");
                        ::core::unreachable!("the generated writer's exact length and retained reservation agree in the declaring module's discipline");
                    },
                }
            }
        }
    }
}

// Justified: the complete key walk and field borrow are reviewed together as one reading boundary.
#[allow(clippy::too_many_lines)]
fn read_tokens(members: &[Member]) -> (TokenStream, TokenStream) {
    let root = generated_local("__root");
    let work = generated_local("__work");
    let head = generated_local("__head");
    let children = generated_local("__children");
    let slots = members
        .iter()
        .map(|member| format_ident!("__value_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let arms = members
        .iter()
        .zip(&slots)
        .map(|(member, slot)| {
            let declared_key = member.place;
            quote! { #declared_key => {
                if #slot.replace(value).is_some() {
                    // Complete canonical validation has already refused duplicate map keys.
                    ::core::unreachable!("validated canonical map cannot repeat a declared key");
                }
            } }
        })
        .collect::<Vec<_>>();
    let borrowed_fields = members
        .iter()
        .zip(&slots)
        .enumerate()
        .map(|(index, (member, slot))| {
            let borrowed = format_ident!("__borrow_{}", member.ident, span = Span::mixed_site());
            let read = match member.kind {
                Kind::Unsigned(min, max) => quote!(::pn_document::__private::borrow_unsigned(#slot, #index, #min, #max)?),
                Kind::Boolean => quote!(::pn_document::__private::borrow_boolean(#slot, #index)?),
                Kind::Bytes(width) => quote!(::pn_document::__private::borrow_bytes::<#width>(#slot, #index)?),
                Kind::Text(max_bytes) => quote!(::pn_document::__private::borrow_text(#slot, #index, #max_bytes)?),
                Kind::Reference => quote!(::pn_document::__private::borrow_reference(#slot, #index)?),
            };
            let value = match member.kind {
                Kind::Unsigned(_, _) => quote!(::pn_document::FieldValue::Unsigned(#borrowed)),
                Kind::Boolean => quote!(::pn_document::FieldValue::Boolean(#borrowed)),
                Kind::Bytes(_) => quote!(::pn_document::FieldValue::Bytes(#borrowed)),
                Kind::Text(_) => quote!(::pn_document::FieldValue::Text(#borrowed)),
                Kind::Reference => quote!(::pn_document::FieldValue::Reference(#borrowed)),
            };
            quote! {
                let #slot = #slot.ok_or(::pn_document::FieldError::Shape(::pn_document::ShapeCause {
                    field: ::core::option::Option::Some(#index), offset: ::core::option::Option::None, kind: ::pn_document::ShapeKind::MissingKey,
                }))?;
                #work.charge_field(1)?;
                let #borrowed = #read;
                let #slot = #value;
            }
        })
        .collect::<Vec<_>>();
    let ledger = generated_local("__ledger");
    let text = generated_local("__text");
    let materialize = members
        .iter()
        .map(|member| {
            let ident = &member.ident;
            let borrowed = format_ident!("__borrow_{}", ident, span = Span::mixed_site());
            match member.kind {
                Kind::Text(_) => quote! {
                    {
                        let mut #text = ::std::string::String::new();
                        #ledger.reserve_string(&mut #text, #borrowed.len()).map_err(|error| match error {
                            ::pn_document::ResourceFailure::Allocation => ::pn_document::StructuralReadError::Resource(error),
                            ::pn_document::ResourceFailure::Representation | ::pn_document::ResourceFailure::Limit | ::pn_document::ResourceFailure::Reservation => {
                                ::core::unreachable!("the generated materializer reserves a held text length under the unbounded, pre-charged account")
                            },
                        })?;
                        #text.push_str(#borrowed);
                        #text
                    }
                },
                Kind::Bytes(_) | Kind::Reference => quote!(*#borrowed),
                Kind::Unsigned(_, _) | Kind::Boolean => quote!(#borrowed),
            }
        })
        .collect::<Vec<_>>();
    (
        quote! {
            // The root head was checked by complete canonical validation.
            let #head = #root.head().unwrap_or_else(|_| ::core::unreachable!("validated root has a readable head"));
            if #head.major != 5 {
                return ::core::result::Result::Err(::pn_document::FieldError::Shape(::pn_document::ShapeCause {
                    field: ::core::option::Option::None, offset: ::core::option::Option::Some(#root.range().0), kind: ::pn_document::ShapeKind::Type,
                }).into());
            }
            #(let mut #slots = ::core::option::Option::None;)*
            // The validated map head and child grammar fix its entire child walk.
            let mut #children = #root.children().unwrap_or_else(|_| ::core::unreachable!("validated map has child cursors"));
            while let ::core::option::Option::Some(key) = #children.next() {
                let key = key.unwrap_or_else(|_| ::core::unreachable!("validated map key cursor remains readable"));
                // Canonical validation has already established the map head's pair count.
                let ::core::option::Option::Some(value) = #children.next() else { ::core::unreachable!("validated map head counts key/value pairs") };
                let value = value.unwrap_or_else(|_| ::core::unreachable!("validated map value cursor remains readable"));
                let key_head = key.head().unwrap_or_else(|_| ::core::unreachable!("validated map key has a readable head"));
                if key_head.major != 0 {
                    return ::core::result::Result::Err(::pn_document::FieldError::Shape(::pn_document::ShapeCause {
                        field: ::core::option::Option::None, offset: ::core::option::Option::Some(key.range().0), kind: ::pn_document::ShapeKind::UnknownKey,
                    }).into());
                }
                match key_head.argument {
                    #(#arms,)*
                    _ => return ::core::result::Result::Err(::pn_document::FieldError::Shape(::pn_document::ShapeCause {
                        field: ::core::option::Option::None, offset: ::core::option::Option::Some(key.range().0), kind: ::pn_document::ShapeKind::UnknownKey,
                    }).into()),
                }
            }
            #(#borrowed_fields)*
        },
        quote! { (#(#materialize,)*) },
    )
}

#[cfg(test)]
mod tests {
    use super::expand_checked;
    use quote::quote;

    fn args() -> proc_macro2::TokenStream {
        quote!(
            owner = "DOCMODEL",
            schema = schema,
            case_type = Case,
            case = Case::Base,
            evidence = EVIDENCE,
            repr = map
        )
    }

    fn refusal(item: proc_macro2::TokenStream) -> String {
        expand_checked(args(), item).expect_err("declaration refused").to_string()
    }

    /// ´test:unit:declaration-settings-refuse-missing-and-unknown´
    #[test]
    fn declaration_settings_refuse_missing_and_unknown() {
        let item = quote!(
            struct Doc {
                #[field(key = 1, min = 0, max = 9)]
                count: u64,
            }
        );
        assert!(
            expand_checked(quote!(repr = map), item.clone())
                .expect_err("missing owner")
                .to_string()
                .contains("requires owner")
        );
        assert!(
            expand_checked(quote!(unknown = true), item)
                .expect_err("unknown setting")
                .to_string()
                .contains("unknown setting")
        );
    }

    /// ´test:unit:declaration-fields-refuse-missing-bound-and-wrong-type´
    #[test]
    fn declaration_fields_refuse_missing_bound_and_wrong_type() {
        assert!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 1, min = 0)]
                    count: u64,
                }
            ))
            .contains("requires max")
        );
        assert!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 1)]
                    count: i64,
                }
            ))
            .contains("unsupported type")
        );
        for name in [
            "case",
            "limits",
            "try_new",
            "read",
            "bytes",
            "__case",
            "__publication",
            "__limits",
        ] {
            let ident = syn::Ident::new(name, proc_macro2::Span::call_site());
            assert!(
                refusal(quote!(struct Doc { #[field(key = 1)] #ident: bool })).contains("reserved by the declaration"),
                "{name}"
            );
        }
        let raw: syn::Ident = syn::parse_str("r#case").expect("raw identifier");
        assert!(
            refusal(quote!(struct Doc { #[field(key = 1)] #raw: bool }))
                .contains("field name r#case is reserved by the declaration")
        );
        assert!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 1)]
                    #[deprecated]
                    count: bool,
                }
            ))
            .contains("attribute is not preserved")
        );
    }

    /// ´test:unit:declaration-case-is-fixed-path´
    #[test]
    fn declaration_case_is_fixed_path() {
        let item = quote!(
            struct Doc {
                #[field(key = 1)]
                count: bool,
            }
        );
        let args = quote!(
            owner = "DOCMODEL",
            schema = schema,
            case_type = Case,
            case = choose_case(),
            evidence = EVIDENCE,
            repr = map
        );
        assert!(
            expand_checked(args, item)
                .expect_err("dynamic case refused")
                .to_string()
                .contains("case must be a path")
        );
    }

    /// ´test:unit:declaration-locations-refuse-duplicate-and-out-of-order-keys´
    #[test]
    fn declaration_locations_refuse_duplicate_and_out_of_order_keys() {
        assert!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 1)]
                    a: bool,
                    #[field(key = 1)]
                    b: bool,
                }
            ))
            .contains("canonical order")
        );
        assert!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 2)]
                    a: bool,
                    #[field(key = 1)]
                    b: bool,
                }
            ))
            .contains("canonical order")
        );
        assert!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 1)]
                    #[field(key = 2)]
                    a: bool,
                }
            ))
            .contains("repeats")
        );
    }

    /// ´test:unit:declaration-rules-refuse-unknown-fields´
    #[test]
    fn declaration_rules_refuse_unknown_fields() {
        assert!(
            refusal(quote!(
                #[body_rule(label = "check", fields(absent), check = check)]
                struct Doc {
                    #[field(key = 1)]
                    present: bool,
                }
            ))
            .contains("names no field")
        );
    }

    /// ´test:unit:deferred-array-refused´
    #[test]
    fn deferred_array_refused() {
        let item = quote!(
            struct Doc {
                #[field(key = 1)]
                present: bool,
            }
        );
        let args = quote!(
            owner = "DOCMODEL",
            schema = schema,
            case_type = Case,
            case = Case::Base,
            evidence = EVIDENCE,
            repr = array
        );
        assert!(
            expand_checked(args, item)
                .expect_err("array deferred")
                .to_string()
                .contains("awaits the envelope body")
        );
    }
}
