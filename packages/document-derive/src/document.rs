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
pub(super) enum Kind {
    Unsigned(u64, u64),
    Boolean,
    Bytes(usize),
    Text(usize),
    Reference,
    Rows,
    Maps(usize, usize),
    Sequence {
        width: usize,
        reference: bool,
        nonempty: bool,
        rule: syn::LitStr,
    },
}

pub(super) struct Member {
    pub(super) field: Field,
    pub(super) ident: Ident,
    pub(super) kind: Kind,
    pub(super) place: u64,
}

fn map_width(cell: &Meta) -> syn::Result<usize> {
    let Meta::List(bytes) = cell else {
        return Err(syn::Error::new_spanned(cell, "document Maps cell must be bytes(width = K)"));
    };
    if !bytes.path.is_ident("bytes") {
        return Err(syn::Error::new_spanned(cell, "document Maps supports only bytes cells"));
    }
    let settings = bytes.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let settings: Vec<_> = settings.iter().collect();
    let [Meta::NameValue(width)] = settings.as_slice() else {
        let reason = if settings.len() > 1 {
            "document Maps cell requires exactly one width"
        } else {
            "document Maps cell requires width"
        };
        return Err(syn::Error::new_spanned(bytes, reason));
    };
    if !width.path.is_ident("width") {
        return Err(syn::Error::new_spanned(width, "document Maps cell requires width"));
    }
    let Expr::Lit(ExprLit {
        lit: Lit::Int(literal), ..
    }) = &width.value
    else {
        return Err(syn::Error::new_spanned(
            width,
            "document Maps width must be an unsuffixed integer literal",
        ));
    };
    if !literal.suffix().is_empty() {
        return Err(syn::Error::new_spanned(width, "document Maps width must be unsuffixed"));
    }
    usize::try_from(number(&width.value, "Maps width")?)
        .map_err(|_| syn::Error::new_spanned(width, "document Maps width exceeds the macro host"))
}

fn rows_kind(list: &syn::MetaList) -> syn::Result<Kind> {
    let entries = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let entries: Vec<_> = entries.iter().collect();
    let Some(Meta::Path(collection)) = entries.first() else {
        return Err(syn::Error::new_spanned(list, "document rows require a collection"));
    };
    let Some(Meta::List(cells)) = entries.get(1) else {
        return Err(syn::Error::new_spanned(list, "document rows require a cells clause"));
    };
    if !cells.path.is_ident("cells") {
        return Err(syn::Error::new_spanned(
            cells,
            "document rows require cells as the second clause",
        ));
    }
    if let Some(extra) = entries.get(2) {
        let reason = if matches!(extra, Meta::List(list) if list.path.is_ident("cells")) {
            "document rows require exactly one cells clause"
        } else {
            "document rows have an unexpected extra clause"
        };
        return Err(syn::Error::new_spanned(extra, reason));
    }
    let cells = cells.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let cells: Vec<_> = cells.iter().collect();
    let [first, second] = cells.as_slice() else {
        return Err(syn::Error::new_spanned(list, "document rows require exactly two cells"));
    };
    if collection.is_ident("arrays") {
        if matches!((first, second), (Meta::Path(a), Meta::Path(b)) if a.is_ident("reference") && b.is_ident("reference")) {
            return Ok(Kind::Rows);
        }
        return Err(syn::Error::new_spanned(
            list,
            "document Arrays support only two reference cells",
        ));
    }
    if collection.is_ident("maps") {
        return Ok(Kind::Maps(map_width(first)?, map_width(second)?));
    }
    Err(syn::Error::new_spanned(
        collection,
        "document rows collection must be arrays or maps",
    ))
}

fn map_field_widths(ty: &Type) -> Result<(usize, usize), &'static str> {
    fn literal_width(expression: &Expr) -> Option<usize> {
        match expression {
            Expr::Group(group) => literal_width(&group.expr),
            Expr::Lit(ExprLit {
                lit: Lit::Int(number), ..
            }) if number.suffix().is_empty() => number.base10_parse::<usize>().ok(),
            _ => None,
        }
    }
    let container = "document rows require Vec<([u8; K], [u8; V])>";
    let Type::Path(path) = ty else { return Err(container) };
    let segments: Vec<_> = path.path.segments.iter().collect();
    let [vec] = segments.as_slice() else { return Err(container) };
    if vec.ident != "Vec" {
        return Err(container);
    }
    let syn::PathArguments::AngleBracketed(arguments) = &vec.arguments else {
        return Err(container);
    };
    let arguments: Vec<_> = arguments.args.iter().collect();
    let [syn::GenericArgument::Type(Type::Tuple(pair))] = arguments.as_slice() else {
        return Err(container);
    };
    let elements: Vec<_> = pair.elems.iter().collect();
    let [Type::Array(key), Type::Array(value)] = elements.as_slice() else {
        return Err(container);
    };
    let width = |array: &syn::TypeArray| {
        let Type::Path(element) = array.elem.as_ref() else {
            return Err("document rows require u8 array elements");
        };
        if !element.path.is_ident("u8") {
            return Err("document rows require u8 array elements");
        }
        literal_width(&array.len).ok_or("document rows array widths require unsuffixed integer literals")
    };
    Ok((width(key)?, width(value)?))
}

fn sequence_field_width(ty: &Type) -> Result<usize, &'static str> {
    let container = "document sequence requires Vec<[u8; N]>";
    let Type::Path(path) = ty else { return Err(container) };
    let segments: Vec<_> = path.path.segments.iter().collect();
    let [vec] = segments.as_slice() else { return Err(container) };
    if vec.ident != "Vec" {
        return Err(container);
    }
    let syn::PathArguments::AngleBracketed(arguments) = &vec.arguments else {
        return Err(container);
    };
    let arguments: Vec<_> = arguments.args.iter().collect();
    let [syn::GenericArgument::Type(Type::Array(array))] = arguments.as_slice() else {
        return Err(container);
    };
    let Type::Path(element) = array.elem.as_ref() else {
        return Err("document sequence requires u8 array elements");
    };
    if !element.path.is_ident("u8") {
        return Err("document sequence requires u8 array elements");
    }
    let Expr::Lit(ExprLit {
        lit: Lit::Int(width), ..
    }) = &array.len
    else {
        return Err("document sequence array width requires an unsuffixed integer literal");
    };
    if !width.suffix().is_empty() {
        return Err("document sequence array width requires an unsuffixed integer literal");
    }
    width
        .base10_parse()
        .map_err(|_| "document sequence array width exceeds the macro host")
}

// Justified: each declared sequence setting has an exact refusal at this single parser owner.
#[allow(clippy::too_many_lines)]
fn sequence_kind(list: &syn::MetaList) -> syn::Result<Kind> {
    let entries = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let (mut cell, mut order, mut distinct, mut nonempty, mut rule) = (None, None, None, None, None);
    for entry in entries {
        match entry {
            Meta::NameValue(pair) if pair.path.is_ident("cell") => {
                if cell.is_some() {
                    return Err(syn::Error::new_spanned(pair, "document sequence repeats cell"));
                }
                cell = Some(match &pair.value {
                    Expr::Path(path) if path.path.is_ident("reference") => (32, true),
                    Expr::Call(bytes_call) if matches!(bytes_call.func.as_ref(), Expr::Path(path) if path.path.is_ident("bytes")) =>
                    {
                        let arguments: Vec<_> = bytes_call.args.iter().collect();
                        let [setting] = arguments.as_slice() else {
                            let message = if arguments.is_empty() {
                                "document sequence bytes cell requires width"
                            } else {
                                "document sequence bytes cell requires exactly one width"
                            };
                            return Err(syn::Error::new_spanned(bytes_call, message));
                        };
                        let Expr::Assign(setting) = setting else {
                            return Err(syn::Error::new_spanned(
                                setting,
                                "document sequence bytes cell requires width",
                            ));
                        };
                        if !matches!(setting.left.as_ref(), Expr::Path(path) if path.path.is_ident("width")) {
                            return Err(syn::Error::new_spanned(
                                setting,
                                "document sequence bytes cell requires width",
                            ));
                        }
                        let Expr::Lit(ExprLit {
                            lit: Lit::Int(width), ..
                        }) = setting.right.as_ref()
                        else {
                            return Err(syn::Error::new_spanned(
                                setting,
                                "document sequence width must be an unsuffixed integer literal",
                            ));
                        };
                        if !width.suffix().is_empty() {
                            return Err(syn::Error::new_spanned(width, "document sequence width must be unsuffixed"));
                        }
                        (
                            width
                                .base10_parse()
                                .map_err(|_| syn::Error::new_spanned(width, "document sequence width exceeds the macro host"))?,
                            false,
                        )
                    }
                    _ => {
                        return Err(syn::Error::new_spanned(
                            pair,
                            "document sequence cell must be bytes(width = N) or reference",
                        ));
                    }
                });
            }
            Meta::NameValue(pair) if pair.path.is_ident("order") => {
                if order.is_some() {
                    return Err(syn::Error::new_spanned(pair, "document sequence repeats order"));
                }
                let Expr::Path(path) = &pair.value else {
                    return Err(syn::Error::new_spanned(
                        pair,
                        "document sequence order must be ascending_bytes",
                    ));
                };
                if !path.path.is_ident("ascending_bytes") {
                    return Err(syn::Error::new_spanned(
                        pair,
                        "document sequence supports only ascending_bytes order",
                    ));
                }
                order = Some(());
            }
            Meta::NameValue(pair) if pair.path.is_ident("distinct") || pair.path.is_ident("nonempty") => {
                let Expr::Lit(ExprLit {
                    lit: Lit::Bool(value), ..
                }) = &pair.value
                else {
                    return Err(syn::Error::new_spanned(
                        pair,
                        "document sequence distinct and nonempty require boolean literals",
                    ));
                };
                let slot = if pair.path.is_ident("distinct") {
                    &mut distinct
                } else {
                    &mut nonempty
                };
                if slot.replace(value.value).is_some() {
                    return Err(syn::Error::new_spanned(
                        pair,
                        "document sequence repeats distinct or nonempty",
                    ));
                }
            }
            Meta::NameValue(pair) if pair.path.is_ident("rule") => {
                let Expr::Lit(ExprLit {
                    lit: Lit::Str(value), ..
                }) = &pair.value
                else {
                    return Err(syn::Error::new_spanned(pair, "document sequence rule must be a label string"));
                };
                if rule.replace(value.clone()).is_some() {
                    return Err(syn::Error::new_spanned(pair, "document sequence repeats rule"));
                }
            }
            other => return Err(syn::Error::new_spanned(other, "document sequence has an unsupported setting")),
        }
    }
    let (width, reference) = cell.ok_or_else(|| syn::Error::new_spanned(list, "document sequence requires cell"))?;
    order.ok_or_else(|| syn::Error::new_spanned(list, "document sequence requires order"))?;
    if !distinct.ok_or_else(|| syn::Error::new_spanned(list, "document sequence requires distinct"))? {
        return Err(syn::Error::new_spanned(list, "document sequence requires distinct = true"));
    }
    let nonempty = nonempty.ok_or_else(|| syn::Error::new_spanned(list, "document sequence requires nonempty"))?;
    let rule = rule.ok_or_else(|| syn::Error::new_spanned(list, "document sequence requires rule"))?;
    Ok(Kind::Sequence {
        width,
        reference,
        nonempty,
        rule,
    })
}

fn emit_getters(members: &[Member], stamped: bool) -> Vec<TokenStream> {
    members
        .iter()
        .map(|member| {
            let ident = &member.ident;
            let docs = member.field.attrs.iter().filter(|attr| attr.path().is_ident("doc"));
            let (return_type, body) = match member.kind {
                Kind::Unsigned(_, _) => (quote!(u64), quote!(self.#ident)),
                Kind::Boolean => (quote!(bool), quote!(self.#ident)),
                Kind::Text(_) => (quote!(&str), quote!(&self.#ident)),
                Kind::Bytes(_) | Kind::Reference | Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => {
                    let ty = &member.field.ty;
                    (quote!(&#ty), quote!(&self.#ident))
                }
            };
            if stamped {
                quote! { #(#docs)*
                    /// Return one immutable declared field without publication work.
                    pub fn #ident(&self) -> #return_type { #body }
                }
            } else {
                quote! { #(#docs)*
                    /// Return this immutable declared field without publication work.
                    pub fn #ident(&self) -> #return_type { #body }
                }
            }
        })
        .collect()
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

// Justified: one field's syntax and bounds are validated together before generating its wire.
#[allow(clippy::too_many_lines)]
pub(super) fn parse_member(mut field: Field, body_mode: bool) -> syn::Result<Member> {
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
    ) || body_mode && matches!(ident.unraw().to_string().as_str(), "namespace" | "version" | "__version")
    {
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
    let mut whole_body = false;
    let mut rows = None;
    let mut sequence = None;
    for entry in entries {
        match entry {
            Meta::Path(path) if path.is_ident("reference") => {
                if reference {
                    return Err(syn::Error::new_spanned(path, "document field repeats reference"));
                }
                reference = true;
            }
            Meta::Path(path) if path.is_ident("body") => {
                if whole_body {
                    return Err(syn::Error::new_spanned(path, "document field repeats body"));
                }
                whole_body = true;
            }
            Meta::List(list) if list.path.is_ident("rows") => {
                if rows.is_some() {
                    return Err(syn::Error::new_spanned(list, "document field repeats rows"));
                }
                rows = Some(rows_kind(&list)?);
            }
            Meta::List(list) if list.path.is_ident("sequence") => {
                if sequence.is_some() {
                    return Err(syn::Error::new_spanned(list, "document field repeats sequence"));
                }
                sequence = Some(sequence_kind(&list)?);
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
    if !body_mode && matches!(rows.as_ref(), Some(Kind::Maps(_, _))) {
        return Err(syn::Error::new_spanned(
            &field,
            "document Maps require envelope complete-body placement",
        ));
    }
    if sequence.is_some() && (!body_mode || !whole_body) {
        return Err(syn::Error::new_spanned(
            &field,
            "document sequence requires envelope complete-body placement",
        ));
    }
    if sequence.is_some() && rows.is_some() {
        return Err(syn::Error::new_spanned(
            &field,
            "document field cannot combine rows and sequence",
        ));
    }
    if sequence.is_some() && (reference || min.is_some() || max.is_some() || width.is_some() || max_bytes.is_some()) {
        return Err(syn::Error::new_spanned(
            &field,
            "document sequence cannot combine scalar field settings",
        ));
    }
    let place = if body_mode {
        if key.is_some() {
            return Err(syn::Error::new_spanned(&field, "envelope body field cannot have a map key"));
        }
        if whole_body {
            if body.is_some() {
                return Err(syn::Error::new_spanned(
                    &field,
                    "document field cannot combine body and body position",
                ));
            }
            u64::MAX
        } else {
            body.ok_or_else(|| syn::Error::new_spanned(&field, "envelope body field requires body position"))?
        }
    } else {
        if body.is_some() {
            return Err(syn::Error::new_spanned(
                &field,
                "document map field cannot have a body position",
            ));
        }
        key.ok_or_else(|| syn::Error::new_spanned(&field, "document map field requires key"))?
    };
    let kind = if let Some(declared) = sequence.as_ref()
        && whole_body
        && body_mode
        && rows.is_none()
        && !reference
        && min.is_none()
        && max.is_none()
        && width.is_none()
        && max_bytes.is_none()
    {
        let Kind::Sequence { width, .. } = declared else {
            unreachable!("parsed sequence kind")
        };
        let actual = sequence_field_width(&field.ty).map_err(|reason| syn::Error::new_spanned(&field, reason))?;
        if actual != *width {
            return Err(syn::Error::new_spanned(
                &field,
                "document sequence field width disagrees with declared cell",
            ));
        }
        declared.clone()
    } else if let Some(declared) = rows.as_ref()
        && whole_body
        && body_mode
        && !reference
        && min.is_none()
        && max.is_none()
        && width.is_none()
        && max_bytes.is_none()
    {
        let declared = declared.clone();
        let wanted = match &declared {
            Kind::Rows => (32, 32),
            Kind::Maps(key, value) => (*key, *value),
            _ => unreachable!("complete-body rows kind is parsed as Arrays or Maps"),
        };
        let actual = map_field_widths(&field.ty).map_err(|reason| syn::Error::new_spanned(&field, reason))?;
        if actual != wanted {
            return Err(syn::Error::new_spanned(
                &field,
                "document rows field widths disagree with declared cells",
            ));
        }
        declared
    } else {
        if rows.is_some() || sequence.is_some() || whole_body {
            return Err(syn::Error::new_spanned(
                &field,
                "document complete body requires supported rows",
            ));
        }
        field_kind(&field, reference, min, max, width, max_bytes)?
    };
    Ok(Member {
        field,
        ident,
        kind,
        place,
    })
}

pub(super) struct Rule {
    pub(super) label: syn::LitStr,
    pub(super) fields: Vec<Ident>,
    pub(super) check: Path,
}

pub(super) fn parse_rule(attr: &Attribute) -> syn::Result<Rule> {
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

pub(super) fn kind_tokens(kind: &Kind, wire: Option<TokenStream>) -> TokenStream {
    match kind {
        Kind::Unsigned(min, max) => quote!(::pn_document::__private::FieldKind::Unsigned { min: #min, max: #max }),
        Kind::Boolean => quote!(::pn_document::__private::FieldKind::Boolean),
        Kind::Bytes(width) => quote!(::pn_document::__private::FieldKind::Bytes { width: #width }),
        Kind::Text(max_bytes) => quote!(::pn_document::__private::FieldKind::Text { max_bytes: #max_bytes }),
        Kind::Reference => quote!(::pn_document::__private::FieldKind::Reference),
        Kind::Rows => quote!(::pn_document::__private::FieldKind::Rows(
            &::pn_document::__private::RowSpec {
                collection: ::pn_document::__private::RowCollection::Arrays,
                cells: &[
                    ::pn_document::__private::FieldKind::Reference,
                    ::pn_document::__private::FieldKind::Reference
                ],
            }
        )),
        Kind::Maps(key, value) => quote!(::pn_document::__private::FieldKind::Rows(
            &::pn_document::__private::RowSpec {
                collection: ::pn_document::__private::RowCollection::Maps,
                cells: &[
                    ::pn_document::__private::FieldKind::Bytes { width: #key },
                    ::pn_document::__private::FieldKind::Bytes { width: #value }
                ],
            }
        )),
        Kind::Sequence {
            width,
            reference,
            nonempty,
            rule,
        } => {
            let wire = wire.expect("envelope sequence has a wire module");
            let cell = if *reference {
                quote!(::pn_document::__private::FieldKind::Reference)
            } else {
                quote!(::pn_document::__private::FieldKind::Bytes { width: #width })
            };
            quote!(::pn_document::__private::FieldKind::Sequence(
                &::pn_document::__private::SequenceSpec {
                    cell: #cell, wire_cell: #wire, ascending: true, distinct: true, nonempty: #nonempty, rule: #rule,
                }
            ))
        }
    }
}

pub(super) fn value_tokens(kind: &Kind, source: &TokenStream) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) => quote!(::pn_document::FieldValue::Unsigned(#source)),
        Kind::Boolean => quote!(::pn_document::FieldValue::Boolean(#source)),
        Kind::Bytes(_) => quote!(::pn_document::FieldValue::Bytes(&#source)),
        Kind::Text(_) => quote!(::pn_document::FieldValue::Text(&#source)),
        Kind::Reference => quote!(::pn_document::FieldValue::Reference(&#source)),
        Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => {
            quote!(::core::compile_error!("rows require the envelope route"))
        }
    }
}

pub(super) fn contribution_tokens(kind: &Kind, source: &TokenStream) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) => quote!(::pn_document::__private::ScalarContribution::Unsigned(#source)),
        Kind::Boolean => quote!(::pn_document::__private::ScalarContribution::Boolean),
        Kind::Bytes(width) => quote!(::pn_document::__private::ScalarContribution::Bytes(#width)),
        Kind::Text(_) => quote!(::pn_document::__private::ScalarContribution::Text(#source.len())),
        Kind::Reference => quote!(::pn_document::__private::ScalarContribution::Reference),
        Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => {
            quote!(::core::compile_error!("rows require the envelope route"))
        }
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
        .map(|field| parse_member(field, false))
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
    let kind_tokens = members
        .iter()
        .map(|member| kind_tokens(&member.kind, None))
        .collect::<Vec<_>>();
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
        Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => quote!(::core::compile_error!("rows require the envelope route")),
    }).collect::<Vec<_>>();
    let wire_types = members
        .iter()
        .map(|member| match member.kind {
            Kind::Unsigned(_, _) => quote!(&'a u64),
            Kind::Boolean => quote!(&'a bool),
            Kind::Text(_) => quote!(&'a str),
            Kind::Bytes(_) => quote!(::pn_document::__private::BytesWire<&'a [u8]>),
            Kind::Reference => quote!(::pn_document::__private::pn_cbor_serde::Ref<[u8; 32]>),
            Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => {
                quote!(::core::compile_error!("rows require the envelope route"))
            }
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
                Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => {
                    quote!(::core::compile_error!("rows require the envelope route"))
                }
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
    let getters = emit_getters(&members, false);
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
    let context = DeclarationContext::Structural(&context);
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

enum DeclarationContext<'a> {
    Structural(&'a EmitContext),
    Envelope(&'a EnvelopeContext),
}

fn emit_value_traits(
    name: &impl quote::ToTokens,
    fields_debug: &[TokenStream],
    fields_equal: &[TokenStream],
    stamped: bool,
) -> TokenStream {
    let version_debug = stamped.then(|| quote!(.field("version", &self.__version)));
    let version_equal = stamped.then(|| quote!(&&self.__version == other.__version));
    quote! {
        impl ::std::fmt::Debug for #name {
            fn fmt(&self, out: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                out.debug_struct(::core::stringify!(#name)).field("case", &self.__case)
                    #version_debug #(#fields_debug)* .finish()
            }
        }
        impl ::std::cmp::PartialEq for #name {
            fn eq(&self, other: &Self) -> bool {
                self.__case == other.__case #version_equal #(&& #fields_equal)*
            }
        }
        impl ::std::cmp::Eq for #name {}
    }
}

fn emit_descriptor(context: &DeclarationContext<'_>) -> TokenStream {
    match context {
        DeclarationContext::Structural(context) => emit_structural_descriptor(context),
        DeclarationContext::Envelope(context) => emit_envelope_descriptor(context),
    }
}

fn emit_constructor(context: &DeclarationContext<'_>) -> TokenStream {
    match context {
        DeclarationContext::Structural(context) => emit_structural_constructor(context),
        DeclarationContext::Envelope(context) => emit_envelope_constructor(context),
    }
}

fn emit_reading(context: &DeclarationContext<'_>) -> TokenStream {
    match context {
        DeclarationContext::Structural(context) => emit_structural_reading(context),
        DeclarationContext::Envelope(context) => emit_envelope_reading(context),
    }
}

fn emit_publication(context: &DeclarationContext<'_>) -> TokenStream {
    match context {
        DeclarationContext::Structural(context) => emit_structural_publication(context),
        DeclarationContext::Envelope(context) => emit_envelope_publication(context),
    }
}

fn emit_structural_descriptor(context: &EmitContext) -> TokenStream {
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
    let traits = emit_value_traits(name, fields_debug, field_equals, false);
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

        #traits

    }
}

fn emit_structural_constructor(context: &EmitContext) -> TokenStream {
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

fn emit_structural_reading(context: &EmitContext) -> TokenStream {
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
                    ::core::result::Result::<_, ::pn_document::StructuralReadError>::Ok(#materialize)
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

fn emit_structural_publication(context: &EmitContext) -> TokenStream {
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
            #[::pn_document::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::bytes")), ret)]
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
                Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => quote!(::core::compile_error!("rows require the envelope route")),
            };
            let value = match member.kind {
                Kind::Unsigned(_, _) => quote!(::pn_document::FieldValue::Unsigned(#borrowed)),
                Kind::Boolean => quote!(::pn_document::FieldValue::Boolean(#borrowed)),
                Kind::Bytes(_) => quote!(::pn_document::FieldValue::Bytes(#borrowed)),
                Kind::Text(_) => quote!(::pn_document::FieldValue::Text(#borrowed)),
                Kind::Reference => quote!(::pn_document::FieldValue::Reference(#borrowed)),
                Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => quote!(::core::compile_error!("rows require the envelope route")),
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
                Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => quote!(::core::compile_error!("rows require the envelope route")),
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

struct EnvelopeContext {
    settings: crate::envelope::Settings,
    input: ItemStruct,
    members: Vec<Member>,
    rule: Option<Rule>,
    wire: Ident,
    accounting: Ident,
    case_binding: Ident,
    namespace_binding: Ident,
    operation_binding: Ident,
    schemas_binding: Ident,
    assignment_binding: Ident,
    evidence_binding: Ident,
    evidence_spec_binding: Ident,
}

pub(crate) fn expand_envelope_checked(
    settings: crate::envelope::Settings,
    input: ItemStruct,
    members: Vec<Member>,
    rule: Option<Rule>,
) -> TokenStream {
    let word = input.ident.to_string();
    let stem = word.chars().enumerate().fold(String::new(), |mut output, (index, letter)| {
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
    let upper = stem.to_uppercase();
    let context = EnvelopeContext {
        settings,
        input,
        members,
        rule,
        wire: format_ident!("__{}_wire", stem),
        accounting: format_ident!("__{}_accounting_layout", stem),
        case_binding: format_ident!("__{}_CASE_BINDING", upper, span = Span::mixed_site()),
        namespace_binding: format_ident!("__{}_NAMESPACE_BINDING", upper, span = Span::mixed_site()),
        operation_binding: format_ident!("__{}_OPERATION_BINDING", upper, span = Span::mixed_site()),
        schemas_binding: format_ident!("__{}_SCHEMAS_BINDING", upper, span = Span::mixed_site()),
        assignment_binding: format_ident!("__{}_ASSIGNMENT_BINDING", upper, span = Span::mixed_site()),
        evidence_binding: format_ident!("__{}_EVIDENCE_BINDING", upper, span = Span::mixed_site()),
        evidence_spec_binding: format_ident!("__{}_EVIDENCE_SPEC", upper, span = Span::mixed_site()),
    };
    let context = DeclarationContext::Envelope(&context);
    let descriptor = emit_descriptor(&context);
    let constructor = emit_constructor(&context);
    let reading = emit_reading(&context);
    let publication = emit_publication(&context);
    quote! { #descriptor #constructor #reading #publication }
}

fn envelope_child(kind: &Kind) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) => quote!(<u64 as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Boolean => quote!(<bool as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Text(_) => quote!(<str as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Bytes(_) | Kind::Sequence { reference: false, .. } => quote!(<::pn_envelope::__private::BytesWire<&'static [u8]> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Reference | Kind::Sequence { reference: true, .. } => quote!(<::pn_envelope::__private::pn_cbor_serde::Ref<[u8; 32]> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Rows => quote!(<Row<'static> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE),
        Kind::Maps(_, _) => quote!(map_profile()),
    }
}

fn envelope_wire_type(kind: &Kind) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) => quote!(&'a u64),
        Kind::Boolean => quote!(&'a bool),
        Kind::Text(_) => quote!(&'a str),
        Kind::Bytes(_) => quote!(::pn_envelope::__private::BytesWire<&'a [u8]>),
        Kind::Reference => quote!(::pn_envelope::__private::pn_cbor_serde::Ref<[u8; 32]>),
        Kind::Rows => quote!(&'a [([u8; 32], [u8; 32])]),
        Kind::Maps(key, value) => quote!(&'a [([u8; #key], [u8; #value])]),
        Kind::Sequence { width, .. } => quote!(&'a [[u8; #width]]),
    }
}

fn envelope_wire_value(kind: &Kind, ident: &Ident) -> TokenStream {
    match kind {
        Kind::Unsigned(_, _) | Kind::Boolean => quote!(&self.#ident),
        Kind::Text(_) => quote!(self.#ident.as_str()),
        Kind::Bytes(_) => quote!(::pn_envelope::__private::BytesWire(self.#ident.as_slice())),
        Kind::Reference => quote!(::pn_envelope::__private::pn_cbor_serde::Ref::from_word(self.#ident)),
        Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => quote!(self.#ident.as_slice()),
    }
}

// Justified: the descriptor emits one contiguous wire layout and its compile-time checks.
#[allow(clippy::too_many_lines)]
fn emit_envelope_descriptor(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let attrs = &context.input.attrs;
    let vis = &context.input.vis;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let case_type = &context.settings.case_type;
    let namespace = &context.settings.namespace;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let cases = &context.settings.cases;
    let schemas = &context.settings.schemas;
    let assignment = &context.settings.assignment;
    let evidence = &context.settings.evidence;
    let case_binding = &context.case_binding;
    let namespace_binding = &context.namespace_binding;
    let operation_binding = &context.operation_binding;
    let schemas_binding = &context.schemas_binding;
    let assignment_binding = &context.assignment_binding;
    let evidence_binding = &context.evidence_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let operation = &context.settings.operation;
    let fields = context.members.iter().map(|member| &member.ident).collect::<Vec<_>>();
    let types = context.members.iter().map(|member| &member.field.ty).collect::<Vec<_>>();
    let child_names = (0..context.members.len())
        .map(|index| format_ident!("child_{}", index))
        .collect::<Vec<_>>();
    let child_profiles = context
        .members
        .iter()
        .map(|member| envelope_child(&member.kind))
        .collect::<Vec<_>>();
    let wire_types = context
        .members
        .iter()
        .map(|member| envelope_wire_type(&member.kind))
        .collect::<Vec<_>>();
    let body_borrows = context.members.iter().any(|member| !matches!(member.kind, Kind::Reference));
    let body_lifetime = body_borrows.then(|| quote!(<'a>));
    let body_in_wire = if body_borrows { quote!(Body<'a>) } else { quote!(Body) };
    let body_profile_type = if body_borrows { quote!(Body<'_>) } else { quote!(Body) };
    let body_static_profile_type = if body_borrows {
        quote!(#wire::Body<'static>)
    } else {
        quote!(#wire::Body)
    };
    let body_positions = (0..context.members.len()).collect::<Vec<_>>();
    let body_keys = (0..context.members.len())
        .map(|index| u64::try_from(index).expect("body position was checked at expansion"))
        .collect::<Vec<_>>();
    let field_kinds = context
        .members
        .iter()
        .map(|member| kind_tokens(&member.kind, Some(quote!(WIRE_CELL))))
        .collect::<Vec<_>>();
    let rows = matches!(context.members[0].kind, Kind::Rows);
    let maps = matches!(context.members[0].kind, Kind::Maps(_, _));
    let sequences = matches!(context.members[0].kind, Kind::Sequence { .. });
    let body_layout = if rows || sequences {
        quote!(::pn_envelope::__private::pn_cbor_serde::Layout::Sequence(child_0))
    } else if maps {
        quote!(::pn_envelope::__private::pn_cbor_serde::Layout::Map {
            key: key_profile,
            value: value_profile
        })
    } else {
        quote!(::pn_envelope::__private::pn_cbor_serde::Layout::Struct(&[
            #(::pn_envelope::__private::pn_cbor_serde::Member::new(::core::stringify!(#fields), ::pn_envelope::__private::pn_cbor_serde::Key::Unsigned(#body_keys), #child_names)),*
        ]))
    };
    let binding_fields = if rows || maps || sequences {
        quote!(&[::pn_envelope::__private::FieldSpec {
            place: ::pn_envelope::__private::FieldPlace::WholeBody,
            kind: #(#field_kinds)*,
        }])
    } else {
        quote!(&[#(::pn_envelope::__private::FieldSpec { place: ::pn_envelope::__private::FieldPlace::Body(#body_positions), kind: #field_kinds }),*])
    };
    let binding_rules = if let Kind::Sequence { rule, .. } = &context.members[0].kind {
        quote!(&[::pn_envelope::__private::BodyRule { label: #rule, fields: &[0] }])
    } else if let Some(rule) = context.rule.as_ref() {
        let label = &rule.label;
        quote!(&[::pn_envelope::__private::BodyRule { label: #label, fields: &[0] }])
    } else {
        quote!(&[])
    };
    let binding_repr = quote!(::pn_envelope::__private::pn_cbor_serde::Repr::Array);
    let body_definition = if let Kind::Sequence { width, reference, .. } = &context.members[0].kind {
        let (word, wire_kind) = if *reference {
            let adapter = quote!(::pn_envelope::__private::pn_cbor_serde::Ref);
            (
                quote!(#adapter::from_word(*word)),
                quote!(<#adapter<[u8; 32]> as ::pn_envelope::__private::__WireCellKind>::IS_REFERENCE),
            )
        } else {
            let adapter = quote!(::pn_envelope::__private::BytesWire);
            (
                quote!(#adapter(&word[..])),
                quote!(<#adapter<&[u8]> as ::pn_envelope::__private::__WireCellKind>::IS_REFERENCE),
            )
        };
        quote! {
            pub(super) const WIRE_CELL: ::pn_envelope::__private::FieldKind = if #wire_kind {
                ::pn_envelope::__private::FieldKind::Reference
            } else {
                ::pn_envelope::__private::FieldKind::Bytes { width: #width }
            };
            pub(super) struct Body<'a> { pub(super) words: &'a [[u8; #width]] }
            impl ::pn_envelope::__private::serde::Serialize for Body<'_> {
                fn serialize<S: ::pn_envelope::__private::serde::Serializer>(&self, serializer: S) -> ::core::result::Result<S::Ok, S::Error> {
                    use ::pn_envelope::__private::serde::ser::SerializeSeq;
                    let mut sequence = serializer.serialize_seq(::core::option::Option::Some(self.words.len()))?;
                    for word in self.words { sequence.serialize_element(&#word)?; }
                    sequence.end()
                }
            }
        }
    } else if let Kind::Maps(key, value) = &context.members[0].kind {
        quote! {
            fn map_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <Body<'static> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            fn key_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <::pn_envelope::__private::BytesWire<&'static [u8]> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            fn value_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile { key_profile() }
            pub(super) struct Body<'a> { pub(super) entries: &'a [([u8; #key], [u8; #value])] }
            impl ::pn_envelope::__private::serde::Serialize for Body<'_> {
                fn serialize<S: ::pn_envelope::__private::serde::Serializer>(&self, serializer: S) -> ::core::result::Result<S::Ok, S::Error> {
                    use ::pn_envelope::__private::serde::ser::SerializeMap;
                    let mut map = serializer.serialize_map(::core::option::Option::Some(self.entries.len()))?;
                    for pair in self.entries {
                        map.serialize_entry(&::pn_envelope::__private::BytesWire(&pair.0[..]), &::pn_envelope::__private::BytesWire(&pair.1[..]))?;
                    }
                    map.end()
                }
            }
        }
    } else if rows {
        quote! {
            fn row_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <Row<'static> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            static ROW_LAYOUT: ::pn_envelope::__private::pn_cbor_serde::Layout =
                ::pn_envelope::__private::pn_cbor_serde::Layout::Tuple(&[reference_profile, reference_profile]);
            fn reference_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <::pn_envelope::__private::pn_cbor_serde::Ref<[u8; 32]> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            pub(super) struct Body<'a> { pub(super) pairs: &'a [([u8; 32], [u8; 32])] }
            struct Row<'a>(&'a ([u8; 32], [u8; 32]));
            impl ::pn_envelope::__private::serde::Serialize for Body<'_> {
                fn serialize<S: ::pn_envelope::__private::serde::Serializer>(&self, serializer: S) -> ::core::result::Result<S::Ok, S::Error> {
                    use ::pn_envelope::__private::serde::ser::SerializeSeq;
                    let mut sequence = serializer.serialize_seq(::core::option::Option::Some(self.pairs.len()))?;
                    for pair in self.pairs { sequence.serialize_element(&Row(pair))?; }
                    sequence.end()
                }
            }
            impl ::pn_envelope::__private::serde::Serialize for Row<'_> {
                fn serialize<S: ::pn_envelope::__private::serde::Serializer>(&self, serializer: S) -> ::core::result::Result<S::Ok, S::Error> {
                    use ::pn_envelope::__private::serde::ser::SerializeTuple;
                    let mut tuple = serializer.serialize_tuple(2)?;
                    tuple.serialize_element(&::pn_envelope::__private::pn_cbor_serde::Ref::from_word(self.0.0))?;
                    tuple.serialize_element(&::pn_envelope::__private::pn_cbor_serde::Ref::from_word(self.0.1))?;
                    tuple.end()
                }
            }
            impl ::pn_envelope::__private::pn_cbor_serde::CodecProfile for Row<'_> {
                const PROFILE: ::pn_envelope::__private::pn_cbor_serde::Profile =
                    match ::pn_envelope::__private::pn_cbor_serde::Profile::declared(
                        ::pn_envelope::__private::pn_cbor_serde::Mode::Canonical,
                        ::pn_envelope::__private::pn_cbor_serde::Repr::Array,
                        ::pn_envelope::__private::pn_cbor_serde::NonePolicy::Explicit,
                        &ROW_LAYOUT,
                    ) {
                        ::core::option::Option::Some(profile) => profile,
                        ::core::option::Option::None => ::core::panic!("row profile disagrees with its tuple"),
                    };
            }
        }
    } else {
        quote! {
            #[derive(::pn_envelope::__private::serde::Serialize)]
            #[serde(crate = "::pn_envelope::__private::serde")]
            pub(super) struct Body #body_lifetime { #(pub(super) #fields: #wire_types,)* }
        }
    };
    let fields_debug = fields
        .iter()
        .map(|field| quote!(.field(::core::stringify!(#field), &self.#field)))
        .collect::<Vec<_>>();
    let fields_equal = fields
        .iter()
        .map(|field| quote!(self.#field == other.#field))
        .collect::<Vec<_>>();
    let traits = emit_value_traits(name, &fields_debug, &fields_equal, true);
    let name_field = context
        .settings
        .name_role
        .as_ref()
        .map(|role| quote!(__pn_name: ::pn_envelope::__private::NameCell<#role>,));
    let name_accounting = context
        .settings
        .name_role
        .as_ref()
        .map(|role| quote!(::pn_envelope::__private::NameCell<#role>,));
    quote! {
        #(#attrs)*
        /// A sealed one-case stamped envelope with immutable retained bytes.
        #vis struct #name {
            #(#fields: #types,)*
            __case: #case_type,
            __version: ::pn_envelope::Version,
            __publication: ::pn_envelope::__private::Publication,
            #name_field
            #[cfg(all(debug_assertions, not(doc)))] __limits: ::pn_envelope::__private::InstanceLimits,
        }
        const _: [(); 1] = [(); <#namespace as ::pn_envelope::Namespace>::LABEL.is_ok() as usize];
        const _: [(); 1] = [(); (#cases.len() == 1) as usize];
        const #namespace_binding: ::pn_envelope::NamespaceLiteral =
            match <#namespace as ::pn_envelope::Namespace>::LABEL {
                ::core::result::Result::Ok(label) => label,
                ::core::result::Result::Err(_) => ::core::panic!("invalid declared namespace"),
            };
        const #case_binding: ::pn_envelope::CaseSpec<#case_type> = #cases[0];
        impl #name {
            /// The one exact case and stamp offered by this declaration.
            pub const OFFERED_CASE: ::pn_envelope::CaseSpec<#case_type> = #case_binding;
        }
        const _: () = assert!(
            ::pn_envelope::__private::declared_pair_accepts(#major, #case_binding.stamp, #stamp_relation),
            "inv:xchg:declared-envelope-pair: offered stamp belongs to the nominal major",
        );
        const _: () = assert!(
            #case_binding.stamp.major() == 0 && #case_binding.stamp.minor() == 0 && #case_binding.stamp.patch() == 0,
            "inv:xchg:declared-envelope-pair: pre-v1 declaration offers 0.0.0",
        );
        #[cfg(all(debug_assertions, not(doc)))]
        const #operation_binding: #operation = #operation;
        #[cfg(all(debug_assertions, not(doc)))]
        const #schemas_binding: &[::pn_envelope::CaseEvidence<#case_type>] = #schemas;
        #[cfg(all(debug_assertions, not(doc)))]
        const #assignment_binding: fn() -> ::core::result::Result<&'static ::pn_envelope::Registry, ::pn_envelope::AssignmentEvidenceError> = #assignment;
        #[cfg(all(debug_assertions, not(doc)))]
        const #evidence_binding: ::pn_envelope::__private::ReadLimits = #evidence;
        #[cfg(all(debug_assertions, not(doc)))]
        static #evidence_spec_binding: ::pn_envelope::__private::EnvelopeEvidenceSpec<'static, #case_type, #operation> =
            ::pn_envelope::__private::EnvelopeEvidenceSpec {
                binding: &#wire::BINDING,
                profile: <#body_static_profile_type as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE,
                namespace: #namespace_binding,
                major: #major,
                stamp_relation: #stamp_relation,
                case: &#case_binding,
                operation: &#operation_binding,
                schemas: #schemas_binding,
                assignment: #assignment_binding,
                limits: &#evidence_binding,
            };
        type #accounting = (#(#types,)* #case_type, ::pn_envelope::Version, ::pn_envelope::__private::Publication, #name_accounting);
        impl ::pn_envelope::DeclaredDocument<#major> for #namespace {}
        mod #wire {
            #(
                fn #child_names() -> ::pn_envelope::__private::pn_cbor_serde::Profile { #child_profiles }
            )*
            pub(super) static BODY_LAYOUT: ::pn_envelope::__private::pn_cbor_serde::Layout =
                #body_layout;
            #[cfg(all(debug_assertions, not(doc)))]
            pub(super) static BINDING: ::pn_envelope::__private::BindingSpec = ::pn_envelope::__private::BindingSpec {
                fields: #binding_fields,
                rules: #binding_rules,
                repr: #binding_repr,
            };
            fn body_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <#body_profile_type as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            fn namespace_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <str as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            fn version_profile() -> ::pn_envelope::__private::pn_cbor_serde::Profile {
                <[u64; 3] as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE
            }
            pub(super) static LAYOUT: ::pn_envelope::__private::pn_cbor_serde::Layout =
                ::pn_envelope::__private::pn_cbor_serde::Layout::Struct(&[
                    ::pn_envelope::__private::pn_cbor_serde::Member::new("namespace", ::pn_envelope::__private::pn_cbor_serde::Key::Unsigned(0), namespace_profile),
                    ::pn_envelope::__private::pn_cbor_serde::Member::new("version", ::pn_envelope::__private::pn_cbor_serde::Key::Unsigned(1), version_profile),
                    ::pn_envelope::__private::pn_cbor_serde::Member::new("body", ::pn_envelope::__private::pn_cbor_serde::Key::Unsigned(2), body_profile),
                ]);
            #body_definition
            impl ::pn_envelope::__private::pn_cbor_serde::CodecProfile for #body_profile_type {
                const PROFILE: ::pn_envelope::__private::pn_cbor_serde::Profile =
                    match ::pn_envelope::__private::pn_cbor_serde::Profile::declared(
                        ::pn_envelope::__private::pn_cbor_serde::Mode::Canonical,
                        ::pn_envelope::__private::pn_cbor_serde::Repr::Array,
                        ::pn_envelope::__private::pn_cbor_serde::NonePolicy::Explicit,
                        &BODY_LAYOUT,
                    ) {
                        ::core::option::Option::Some(profile) => profile,
                        ::core::option::Option::None => ::core::panic!("envelope body profile disagrees with its descriptor"),
                    };
            }
            #[derive(::pn_envelope::__private::serde::Serialize)]
            #[serde(crate = "::pn_envelope::__private::serde")]
            pub(super) struct Wire<'a> {
                pub(super) namespace: &'a str,
                pub(super) version: [u64; 3],
                pub(super) body: #body_in_wire,
            }
            impl ::pn_envelope::__private::pn_cbor_serde::CodecProfile for Wire<'_> {
                const PROFILE: ::pn_envelope::__private::pn_cbor_serde::Profile =
                    match ::pn_envelope::__private::pn_cbor_serde::Profile::declared(
                        ::pn_envelope::__private::pn_cbor_serde::Mode::Canonical,
                        ::pn_envelope::__private::pn_cbor_serde::Repr::Map,
                        ::pn_envelope::__private::pn_cbor_serde::NonePolicy::Explicit,
                        &LAYOUT,
                    ) {
                        ::core::option::Option::Some(profile) => profile,
                        ::core::option::Option::None => ::core::panic!("envelope profile disagrees with its descriptor"),
                    };
            }
            #[cfg(all(debug_assertions, not(doc)))]
            pub(super) static EVIDENCE_CELL: ::pn_envelope::__private::EnvelopeEvidenceCell =
                ::pn_envelope::__private::EnvelopeEvidenceCell::new();
        }
        #traits
    }
}

// Justified: construction emits one ordered admission path before the document escapes.
#[allow(clippy::too_many_lines)]
fn emit_envelope_constructor(context: &EnvelopeContext) -> TokenStream {
    if matches!(context.members[0].kind, Kind::Sequence { .. }) {
        return emit_sequence_constructor(context);
    }
    if matches!(context.members[0].kind, Kind::Maps(_, _)) {
        return emit_map_constructor(context);
    }
    if matches!(context.members[0].kind, Kind::Rows) {
        return emit_rows_constructor(context);
    }
    let name = &context.input.ident;
    let stamp = generated_local("__stamp");
    let work = generated_local("__work");
    let body = generated_local("__body");
    let typed = generated_local("__typed");
    let plan = generated_local("__plan");
    let publication = generated_local("__publication");
    let case_type = &context.settings.case_type;
    let owner = &context.settings.owner;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let case_binding = &context.case_binding;
    let namespace_binding = &context.namespace_binding;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let fields = context.members.iter().map(|member| &member.ident).collect::<Vec<_>>();
    let field_types = context.members.iter().map(|member| &member.field.ty).collect::<Vec<_>>();
    let arguments = context
        .members
        .iter()
        .map(|member| format_ident!("__argument_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let values = context
        .members
        .iter()
        .map(|member| format_ident!("__value_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let value_expressions = context
        .members
        .iter()
        .zip(&arguments)
        .map(|(member, argument)| value_tokens(&member.kind, &quote!(#argument)))
        .collect::<Vec<_>>();
    let field_kinds = context
        .members
        .iter()
        .map(|member| kind_tokens(&member.kind, Some(quote!(#wire::WIRE_CELL))))
        .collect::<Vec<_>>();
    let field_indices = (0..context.members.len()).collect::<Vec<_>>();
    let contributions = context
        .members
        .iter()
        .zip(&arguments)
        .map(|(member, argument)| contribution_tokens(&member.kind, &quote!(#argument)))
        .collect::<Vec<_>>();
    let text_lengths = context
        .members
        .iter()
        .zip(&arguments)
        .filter(|(member, _)| matches!(member.kind, Kind::Text(_)))
        .map(|(_, argument)| quote! { #typed = #typed.checked_add(#argument.len()).unwrap_or_else(|| ::core::unreachable!("held text storage bounds its length")); })
        .collect::<Vec<_>>();
    let getters = emit_getters(&context.members, true);
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    quote! {
        impl #name {
            /// Validate a requested case and body, reserve its exact output, and seal it.
            ///
            /// # Errors
            /// Returns the first case, field or resource refusal.
            // Justified: each argument is one declared body field or the required construction context.
            #[allow(clippy::too_many_arguments)]
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::try_new")), ret)]
            pub fn try_new(case: #case_type, #(#arguments: #field_types,)* limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredConstructError>
            {
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(
                    &#wire::EVIDENCE_CELL, &#evidence_spec_binding,
                );
                if case != #case_binding.case {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredConstructError::Case(::pn_envelope::PairFault::UnofferedCase));
                }
                let #stamp = #case_binding.stamp;
                let limits = limits;
                #(let #values = #value_expressions;)*
                let mut #work = ::pn_envelope::__private::PredicateWork::new(limits.validation_work, limits.depth);
                #(
                    #work.charge_field(1)?;
                    ::pn_envelope::__private::validate_field(#values, #field_kinds, #field_indices, ::core::option::Option::None)?;
                )*
                let #body = [#(#contributions),*];
                let mut #typed = ::std::mem::size_of::<#accounting>();
                #(#text_lengths)*
                let #plan = ::pn_envelope::__private::PublicationPlan::derive_envelope(
                    #namespace_binding.as_str().len(), [#stamp.major(), #stamp.minor(), #stamp.patch()],
                    &#body, #typed, &limits,
                )?;
                let #publication = ::pn_envelope::__private::Publication::reserve(#plan)?;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_declared_pair(#major, #stamp, #stamp_relation);
                ::core::result::Result::Ok(Self {
                    #(#fields: #arguments,)* __case: case, __version: #stamp, __publication: #publication,
                    #name_cell
                    #[cfg(all(debug_assertions, not(doc)))] __limits: limits,
                })
            }

            /// Return the checked namespace of this declaration.
            pub const fn namespace(&self) -> ::pn_envelope::NamespaceLiteral { #namespace_binding }
            /// Return the exact complete version of this document.
            pub fn version(&self) -> ::pn_envelope::Version { self.__version }
            /// Return its sole declared case.
            pub fn case(&self) -> #case_type { self.__case }
            #(#getters)*
        }
    }
}

fn emit_sequence_constructor(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let field = &context.members[0].ident;
    let ty = &context.members[0].field.ty;
    let Kind::Sequence { width, nonempty, .. } = &context.members[0].kind else {
        unreachable!("sequence emitter kind")
    };
    let case_type = &context.settings.case_type;
    let owner = &context.settings.owner;
    let namespace_binding = &context.namespace_binding;
    let case_binding = &context.case_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    let case = generated_local("__case");
    let words = generated_local("__words");
    let limits = generated_local("__limits");
    let stamp = generated_local("__stamp");
    let work = generated_local("__work");
    let error = generated_local("__error");
    let storage = generated_local("__storage");
    let typed = generated_local("__typed");
    let plan = generated_local("__plan");
    let publication = generated_local("__publication");
    quote! {
        impl #name {
            /// Validate a requested case and flat sequence, then reserve its publication.
            ///
            /// # Errors
            /// Returns the first case, sequence constraint or resource refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::try_new")), ret)]
            pub fn try_new(case: #case_type, words: #ty, limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredConstructError> {
                let #case = case;
                let #words = words;
                let #limits = limits;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(&#wire::EVIDENCE_CELL, &#evidence_spec_binding);
                if #case != #case_binding.case {
                    return Err(::pn_envelope::DeclaredConstructError::Case(::pn_envelope::PairFault::UnofferedCase));
                }
                let #stamp = #case_binding.stamp;
                let mut #work = ::pn_envelope::__private::PredicateWork::with_scratch(#limits.validation_work, #limits.depth, #limits.scratch_bytes);
                ::pn_envelope::__private::checked_sequence::<#width>(&#words, #nonempty, 0, &mut #work)
                    .map_err(|#error| match #error {
                        ::pn_envelope::__private::RowCheckError::Fields(cause) => ::pn_envelope::DeclaredConstructError::Fields(cause),
                        ::pn_envelope::__private::RowCheckError::Resource(cause) => ::pn_envelope::DeclaredConstructError::Resource(cause),
                    })?;
                let #storage = #words.capacity().checked_mul(::core::mem::size_of::<[u8; #width]>())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #typed = ::core::mem::size_of::<#accounting>().checked_add(#storage)
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #plan = ::pn_envelope::__private::PublicationPlan::derive_envelope_sequence::<#width>(
                    #namespace_binding.as_str().len(), [#stamp.major(), #stamp.minor(), #stamp.patch()], #words.len(), #typed, &#limits,
                )?;
                #work.admit_scratch_bytes(#plan.frame_bytes()?)?;
                let #publication = ::pn_envelope::__private::Publication::reserve_in(#plan, #work.ledger())?;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_declared_pair(#major, #stamp, #stamp_relation);
                Ok(Self { #field: #words, __case: #case, __version: #stamp, __publication: #publication,
                    #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: #limits })
            }
            /// Return the checked namespace.
            pub const fn namespace(&self) -> ::pn_envelope::NamespaceLiteral { #namespace_binding }
            /// Return the complete version.
            pub fn version(&self) -> ::pn_envelope::Version { self.__version }
            /// Return the sole case.
            pub fn case(&self) -> #case_type { self.__case }
            /// Return the immutable authored words.
            pub fn #field(&self) -> &#ty { &self.#field }
        }
    }
}

fn emit_map_constructor(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let field = &context.members[0].ident;
    let ty = &context.members[0].field.ty;
    let Kind::Maps(key, value) = &context.members[0].kind else {
        unreachable!("map emitter has map kind")
    };
    let case_type = &context.settings.case_type;
    let owner = &context.settings.owner;
    let namespace_binding = &context.namespace_binding;
    let case_binding = &context.case_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let case = generated_local("__case");
    let entries = generated_local("__entries");
    let limits = generated_local("__limits");
    let stamp = generated_local("__stamp");
    let work = generated_local("__work");
    let error = generated_local("__error");
    let storage = generated_local("__storage");
    let typed = generated_local("__typed");
    let plan = generated_local("__plan");
    let publication = generated_local("__publication");
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    quote! {
        impl #name {
            /// Validate a requested case and complete byte map, then reserve and seal it.
            ///
            /// # Errors
            /// Returns the first case, map-order or resource refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::try_new")), ret)]
            pub fn try_new(case: #case_type, entries: #ty, limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredConstructError> {
                let #case = case;
                let #entries = entries;
                let #limits = limits;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(&#wire::EVIDENCE_CELL, &#evidence_spec_binding);
                if #case != #case_binding.case {
                    return Err(::pn_envelope::DeclaredConstructError::Case(::pn_envelope::PairFault::UnofferedCase));
                }
                let #stamp = #case_binding.stamp;
                let mut #work = ::pn_envelope::__private::PredicateWork::with_scratch(#limits.validation_work, #limits.depth, #limits.scratch_bytes);
                ::pn_envelope::__private::checked_byte_map::<#key, #value>(&#entries, 0, &mut #work)
                    .map_err(|#error| match #error {
                        ::pn_envelope::__private::RowCheckError::Fields(cause) => ::pn_envelope::DeclaredConstructError::Fields(cause),
                        ::pn_envelope::__private::RowCheckError::Resource(cause) => ::pn_envelope::DeclaredConstructError::Resource(cause),
                    })?;
                let #storage = #entries.capacity().checked_mul(::core::mem::size_of::<([u8; #key], [u8; #value])>())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #typed = ::core::mem::size_of::<#accounting>().checked_add(#storage)
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #plan = ::pn_envelope::__private::PublicationPlan::derive_envelope_byte_map::<#key, #value>(
                    #namespace_binding.as_str().len(), [#stamp.major(), #stamp.minor(), #stamp.patch()], #entries.len(), #typed, &#limits,
                )?;
                #work.admit_scratch_bytes(#plan.frame_bytes()?)?;
                let #publication = ::pn_envelope::__private::Publication::reserve_in(#plan, #work.ledger())?;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_declared_pair(#major, #stamp, #stamp_relation);
                Ok(Self { #field: #entries, __case: #case, __version: #stamp, __publication: #publication,
                    #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: #limits })
            }
            /// Return the checked namespace of this declaration.
            pub const fn namespace(&self) -> ::pn_envelope::NamespaceLiteral { #namespace_binding }
            /// Return its complete version.
            pub fn version(&self) -> ::pn_envelope::Version { self.__version }
            /// Return its sole declared case.
            pub fn case(&self) -> #case_type { self.__case }
            /// Return the immutable authored entries.
            pub fn #field(&self) -> &#ty { &self.#field }
        }
    }
}

fn emit_rows_constructor(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let field = &context.members[0].ident;
    let ty = &context.members[0].field.ty;
    let rule = context
        .rule
        .as_ref()
        .unwrap_or_else(|| unreachable!("rows emitter has one parsed rule"));
    let check = &rule.check;
    let case_type = &context.settings.case_type;
    let owner = &context.settings.owner;
    let namespace_binding = &context.namespace_binding;
    let case_binding = &context.case_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    let case = generated_local("__case");
    let pairs = generated_local("__pairs");
    let limits = generated_local("__limits");
    let stamp = generated_local("__stamp");
    let work = generated_local("__work");
    let rows = generated_local("__rows");
    let accepted = generated_local("__accepted");
    let contribution_work = generated_local("__contribution_work");
    let storage = generated_local("__storage");
    let typed = generated_local("__typed");
    let plan = generated_local("__plan");
    let publication = generated_local("__publication");
    quote! {
        impl #name {
            /// Validate a requested case and complete pair body, then reserve and seal it.
            ///
            /// # Errors
            /// Returns the first case, predicate or resource refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::try_new")), ret)]
            pub fn try_new(case: #case_type, pairs: #ty, limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredConstructError>
            {
                let #case = case;
                let #pairs = pairs;
                let #limits = limits;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(&#wire::EVIDENCE_CELL, &#evidence_spec_binding);
                if #case != #case_binding.case {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredConstructError::Case(::pn_envelope::PairFault::UnofferedCase));
                }
                let #stamp = #case_binding.stamp;
                let mut #work = ::pn_envelope::__private::PredicateWork::with_scratch(
                    #limits.validation_work, #limits.depth, #limits.scratch_bytes,
                );
                let #rows = ::pn_envelope::__private::checked_reference_pairs(&#pairs, &mut #work)?;
                let #accepted = #check(#rows, &mut #work).map_err(|cause| {
                    ::pn_envelope::DeclaredConstructError::Fields(::pn_envelope::__private::FieldError::Predicate { rule: 0, cause })
                })?;
                if !#accepted {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredConstructError::Fields(
                        ::pn_envelope::__private::FieldError::Rule(::pn_envelope::__private::RuleCause { rule: 0, offset: ::core::option::Option::None })
                    ));
                }
                let #contribution_work = #pairs.len().checked_mul(2)
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                #work.charge_field(#contribution_work)?;
                let #storage = #pairs.capacity().checked_mul(::core::mem::size_of::<([u8; 32], [u8; 32])>())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #typed = ::core::mem::size_of::<#accounting>().checked_add(#storage)
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #plan = ::pn_envelope::__private::PublicationPlan::derive_envelope_rows(
                    #namespace_binding.as_str().len(), [#stamp.major(), #stamp.minor(), #stamp.patch()],
                    #pairs.len(), #typed, &#limits,
                )?;
                #work.admit_scratch_bytes(#plan.frame_bytes()?)?;
                let #publication = ::pn_envelope::__private::Publication::reserve_in(#plan, #work.ledger())?;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_declared_pair(#major, #stamp, #stamp_relation);
                ::core::result::Result::Ok(Self {
                    #field: #pairs, __case: #case, __version: #stamp, __publication: #publication,
                    #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: #limits,
                })
            }
            /// Return the checked namespace of this declaration.
            pub const fn namespace(&self) -> ::pn_envelope::NamespaceLiteral { #namespace_binding }
            /// Return its complete version.
            pub fn version(&self) -> ::pn_envelope::Version { self.__version }
            /// Return its sole declared #case.
            pub fn #case(&self) -> #case_type { self.__case }
            /// Return the immutable authored pair #rows.
            pub fn #field(&self) -> &#ty { &self.#field }
        }
    }
}

fn emit_stored_companion(context: &EnvelopeContext) -> Option<TokenStream> {
    let name = &context.input.ident;
    if let (
        Some(role),
        Kind::Sequence {
            width,
            nonempty,
            reference,
            ..
        },
    ) = (context.settings.name_role.as_ref(), &context.members[0].kind)
    {
        let case_type = &context.settings.case_type;
        let case_binding = &context.case_binding;
        let namespace_binding = &context.namespace_binding;
        let wire = &context.wire;
        let owner = &context.settings.owner;
        Some(quote! {
            impl ::pn_envelope::__private::StoredBinding for #name {
                type Case = #case_type;
                type Stamp = ::pn_envelope::Version;
                type Role = #role;
                const NAMESPACE: &'static str = #namespace_binding.as_str();
                const VERSION: [u64; 3] = [#case_binding.stamp.major(), #case_binding.stamp.minor(), #case_binding.stamp.patch()];
                const PROFILE: ::pn_envelope::__private::pn_cbor_serde::Profile =
                    <#wire::Wire<'static> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE;
                const NONEMPTY: bool = #nonempty;
                const REFERENCE: bool = #reference;
                const CASE: Self::Case = #case_binding.case;
                const STAMP: Self::Stamp = #case_binding.stamp;
            }
            impl #name {
                /// Seal a declared flat sequence through private storage and complete frozen-byte verification.
                ///
                /// # Errors
                /// Returns the first admission, source, codec, store, freeze or read-back refusal.
                #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::seal_to")), ret, err(Debug))]
                pub fn seal_to<P, S>(
                    source: &mut P,
                    count: usize,
                    claim: ::pn_envelope::SourceClaim,
                    transfer_buffer_bytes: usize,
                    store: &mut S,
                    limits: ::pn_envelope::StreamLimits,
                    cancel: &dyn ::pn_envelope::Cancellation,
                ) -> ::core::result::Result<
                    ::pn_envelope::StoredDoc<Self, <S::Transaction as ::pn_envelope::SealTransaction>::Snapshot>,
                    ::pn_envelope::SealError<P::Error, S::Error>,
                >
                where
                    P: ::pn_envelope::SequenceSource<#width>,
                    S: ::pn_envelope::SealStore + ::core::fmt::Debug,
                    S::Transaction: ::core::fmt::Debug,
                    <S::Transaction as ::pn_envelope::SealTransaction>::Snapshot: ::core::fmt::Debug,
                {
                    ::pn_envelope::__private::seal_flat_sequence::<#width, Self, P, S>(
                        source, count, claim, transfer_buffer_bytes, store, limits, cancel,
                    )
                }
            }
        })
    } else {
        None
    }
}

fn emit_envelope_publication(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let seal_companion = emit_stored_companion(context);
    let result = generated_local("__result");
    let wire_value = generated_local("__wire_value");
    let owner = &context.settings.owner;
    let name_method = context.settings.name_role.as_ref().map(|role| quote! {
        /// Return the retained name of this complete stamped document.
        ///
        /// # Panics
        /// A defect of the fixed generated byte writer or a poisoned byte-publication latch can panic.
        #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::name")), ret)]
        pub fn name(&self) -> &::pn_envelope::Name<#role> {
            self.__pn_name.get_or_init(|| self.bytes())
        }
    });
    let wire = &context.wire;
    let namespace_binding = &context.namespace_binding;
    let fields = context.members.iter().map(|member| &member.ident).collect::<Vec<_>>();
    let wire_values = context
        .members
        .iter()
        .map(|member| envelope_wire_value(&member.kind, &member.ident))
        .collect::<Vec<_>>();
    let body_value = if matches!(context.members[0].kind, Kind::Maps(_, _)) {
        let field = &context.members[0].ident;
        quote!(#wire::Body { entries: &self.#field })
    } else if matches!(context.members[0].kind, Kind::Rows) {
        let field = &context.members[0].ident;
        quote!(#wire::Body { pairs: &self.#field })
    } else if matches!(context.members[0].kind, Kind::Sequence { .. }) {
        let field = &context.members[0].ident;
        quote!(#wire::Body { words: &self.#field })
    } else {
        quote!(#wire::Body { #(#fields: #wire_values,)* })
    };
    quote! {
        #seal_companion
        impl #name {
            #name_method
            /// Return the immutable complete bytes, writing at most once.
            ///
            /// # Panics
            /// A defect of the fixed generated writer or a poisoned one-shot latch can panic.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::bytes")), ret)]
            pub fn bytes(&self) -> ::pn_envelope::__private::ByteLease {
                let #result = self.__publication.bytes(|output, scratch, limits| {
                    let #wire_value = #wire::Wire {
                        namespace: #namespace_binding.as_str(),
                        version: [self.__version.major(), self.__version.minor(), self.__version.patch()],
                        body: #body_value,
                    };
                    let written = ::pn_envelope::__private::pn_cbor_serde::to_slice(
                        &#wire_value,
                        &<#wire::Wire<'_> as ::pn_envelope::__private::pn_cbor_serde::CodecProfile>::PROFILE,
                        output, scratch, limits,
                    )?;
                    #[cfg(all(debug_assertions, not(doc)))] {
                        if let ::core::option::Option::Some(complete) = output.get(..written) {
                            ::pn_envelope::__private::assert_envelope_membership(complete, &self.__limits, &#wire::EVIDENCE_CELL);
                        }
                    }
                    ::core::result::Result::Ok(written)
                });
                // Only this generated wire and its admitted profile can reach this arm.
                match #result {
                    ::core::result::Result::Ok(lease) => lease,
                    ::core::result::Result::Err(::pn_envelope::__private::PublicationWriteError::Reservation { present }) => {
                        // (´[PEERNETWORK-inv:xchg:document-budget]´) Construction installed the reservation before escape.
                        ::core::debug_assert!(::pn_envelope::__private::reservation_present(present), "inv:xchg:document-budget: reservation present");
                        ::core::unreachable!("the generated envelope has its pre-seal reservation on first demand in the declaring module's discipline");
                    },
                    ::core::result::Result::Err(::pn_envelope::__private::PublicationWriteError::Writer { succeeded }) => {
                        // (´[PEERNETWORK-inv:xchg:document-budget]´) The admitted fixed wire and profile cannot refuse.
                        ::core::debug_assert!(::pn_envelope::__private::writer_succeeded(succeeded), "inv:xchg:document-budget: writer succeeded");
                        ::core::unreachable!("the admitted generated envelope writer has no refusing event or exhausted resource in the declaring module's discipline");
                    },
                    ::core::result::Result::Err(::pn_envelope::__private::PublicationWriteError::Extent { written, expected, length, frames, expected_frames }) => {
                        // (´[PEERNETWORK-inv:xchg:document-budget]´) Exact derived extent and retained storage agree.
                        ::core::debug_assert!(::pn_envelope::__private::complete_extent(written, expected, length, frames, expected_frames), "inv:xchg:document-budget: complete extent");
                        ::core::unreachable!("the generated envelope writer's exact length and retained reservation agree in the declaring module's discipline");
                    },
                }
            }
        }
    }
}

// Justified: reading emits the complete ordered stages over one validated borrowed root.
#[allow(clippy::too_many_lines)]
fn emit_envelope_reading(context: &EnvelopeContext) -> TokenStream {
    if matches!(context.members[0].kind, Kind::Sequence { .. }) {
        return emit_sequence_reading(context);
    }
    if matches!(context.members[0].kind, Kind::Maps(_, _)) {
        return emit_map_reading(context);
    }
    if matches!(context.members[0].kind, Kind::Rows) {
        return emit_rows_reading(context);
    }
    let name = &context.input.ident;
    let stage = generated_local("__stage");
    let usage = generated_local("__usage");
    let view = generated_local("__view");
    let root = generated_local("__root");
    let header = generated_local("__header");
    let body_head = generated_local("__body_head");
    let children = generated_local("__children");
    let work = generated_local("__work");
    let item = generated_local("__item");
    let typed = generated_local("__typed");
    let publication = generated_local("__publication");
    let fields_value = generated_local("__fields");
    let ledger = generated_local("__ledger");
    let owner = &context.settings.owner;
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let case_binding = &context.case_binding;
    let namespace_binding = &context.namespace_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let fields = context.members.iter().map(|member| &member.ident).collect::<Vec<_>>();
    let arguments = context
        .members
        .iter()
        .map(|member| format_ident!("__argument_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let borrowed = context
        .members
        .iter()
        .map(|member| format_ident!("__borrow_{}", member.ident, span = Span::mixed_site()))
        .collect::<Vec<_>>();
    let indices = (0..context.members.len()).collect::<Vec<_>>();
    let count = u64::try_from(context.members.len()).expect("body count was checked at expansion");
    let reads = context
        .members
        .iter()
        .zip(&indices)
        .map(|(member, index)| match member.kind {
            Kind::Unsigned(min, max) => quote!(::pn_envelope::__private::borrow_unsigned(#item, #index, #min, #max)?),
            Kind::Boolean => quote!(::pn_envelope::__private::borrow_boolean(#item, #index)?),
            Kind::Bytes(width) => quote!(::pn_envelope::__private::borrow_bytes::<#width>(#item, #index)?),
            Kind::Text(max_bytes) => quote!(::pn_envelope::__private::borrow_text(#item, #index, #max_bytes)?),
            Kind::Reference => quote!(::pn_envelope::__private::borrow_reference(#item, #index)?),
            Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => {
                quote!(::core::compile_error!("rows use the complete body route"))
            }
        })
        .collect::<Vec<_>>();
    let text_lengths = context.members.iter().zip(&borrowed)
        .filter(|(member,_)| matches!(member.kind, Kind::Text(_)))
        .map(|(_,value)| quote! { #typed = #typed.checked_add(#value.len()).unwrap_or_else(|| ::core::unreachable!("held borrowed text bounds its length")); })
        .collect::<Vec<_>>();
    let materialized = context.members.iter().zip(&borrowed).map(|(member,borrowed)| {
        match member.kind {
            Kind::Text(_) => quote! {{
                let mut text = ::std::string::String::new();
                #ledger.reserve_string(&mut text, #borrowed.len()).map_err(|error| match error {
                    ::pn_envelope::__private::ResourceFailure::Allocation => ::pn_envelope::DeclaredReadError::Resource(error),
                    ::pn_envelope::__private::ResourceFailure::Representation | ::pn_envelope::__private::ResourceFailure::Limit | ::pn_envelope::__private::ResourceFailure::Reservation =>
                        ::core::unreachable!("a validated held text has a finite pre-charged allocation under the unbounded ledger"),
                })?;
                text.push_str(#borrowed);
                text
            }},
            Kind::Bytes(_) | Kind::Reference => quote!(*#borrowed),
            Kind::Unsigned(_,_) | Kind::Boolean => quote!(#borrowed),
            Kind::Rows | Kind::Maps(_, _) | Kind::Sequence { .. } => quote!(::core::compile_error!("rows use the complete body route")),
        }
    }).collect::<Vec<_>>();
    quote! {
        impl #name {
            /// Read a complete canonical envelope into one immutable declared document.
            ///
            /// # Errors
            /// Returns the first resource, canonical, header, pair, body or patch refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::read")), ret)]
            pub fn read(bytes: &[u8], limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredReadError>
            {
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(
                    &#wire::EVIDENCE_CELL, &#evidence_spec_binding,
                );
                let mut #stage = ::pn_envelope::__private::Stage::Prerequisites;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Input);
                if bytes.len() > limits.input_bytes { return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Resource(::pn_envelope::__private::ResourceFailure::Limit)); }
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Canonical);
                let mut #usage = ::pn_envelope::__private::pn_cbor_serde::decode::CanonicalUsage::default();
                let #view = ::pn_envelope::__private::pn_cbor_serde::decode::view::validate_view(bytes, limits.canonical_allocation_bytes, &mut #usage)
                    .map_err(::pn_envelope::DeclaredReadError::Canonical)?;
                let #root = #view.root().unwrap_or_else(|_| ::core::unreachable!("complete canonical validation gives one root"));
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Header);
                let #header = ::pn_envelope::__private::declared_header(
                    #root, #namespace_binding.as_str(), #major, #case_binding.stamp.minor(), #stamp_relation,
                )?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Minor);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Shape);
                let #body_head = #header.body.head().unwrap_or_else(|_| ::core::unreachable!("validated body has a readable head"));
                if #body_head.major != 4 {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Fields(::pn_envelope::__private::FieldError::Shape(::pn_envelope::__private::ShapeCause {
                        field: ::core::option::Option::None, offset: ::core::option::Option::Some(#header.body.range().0), kind: ::pn_envelope::__private::ShapeKind::Type,
                    })));
                }
                if #body_head.argument != #count {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Fields(::pn_envelope::__private::FieldError::Shape(::pn_envelope::__private::ShapeCause {
                        field: ::core::option::Option::None, offset: ::core::option::Option::Some(#header.body.range().0), kind: ::pn_envelope::__private::ShapeKind::Count,
                    })));
                }
                let mut #children = #header.body.children().unwrap_or_else(|_| ::core::unreachable!("validated body array has child cursors"));
                let mut #work = ::pn_envelope::__private::PredicateWork::new(limits.validation_work, limits.depth);
                #(
                    let #item = #children.next()
                        .unwrap_or_else(|| ::core::unreachable!("validated body count supplies every declared child"))
                        .unwrap_or_else(|_| ::core::unreachable!("validated child cursor remains readable"));
                    #work.charge_field(1)?;
                    let #borrowed = #reads;
                )*
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Instance);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Patch);
                if !::pn_envelope::__private::exact_stamp(#header.stamp, #case_binding.stamp) {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Patch(#header.stamp));
                }
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_membership(bytes, &limits, &#wire::EVIDENCE_CELL);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Materialize);
                let mut #typed = ::std::mem::size_of::<#accounting>();
                #(#text_lengths)*
                let (#publication, #fields_value) = ::pn_envelope::__private::Publication::retained_with(
                    bytes, #typed, &limits,
                    |#ledger| -> ::core::result::Result<_, ::pn_envelope::DeclaredReadError> {
                        ::core::result::Result::Ok((#(#materialized,)*))
                    },
                )?;
                let (#(#arguments,)*) = #fields_value;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Sealed);
                #[cfg(all(debug_assertions, not(doc)))] {
                    ::pn_envelope::__private::assert_declared_pair(#major, #header.stamp, #stamp_relation);
                    ::pn_envelope::__private::assert_exact_stamp(#header.stamp, #case_binding.stamp);
                }
                let _ = #stage;
                ::core::result::Result::Ok(Self {
                    #(#fields: #arguments,)* __case: #case_binding.case, __version: #header.stamp,
                    __publication: #publication, #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: limits,
                })
            }
        }
    }
}

// Justified: the generated reader keeps the ordered stage and resource ledger in one hygienic expansion.
#[allow(clippy::too_many_lines)]
fn emit_sequence_reading(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let field = &context.members[0].ident;
    let Kind::Sequence { width, nonempty, .. } = &context.members[0].kind else {
        unreachable!("sequence reader kind")
    };
    let owner = &context.settings.owner;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let namespace_binding = &context.namespace_binding;
    let case_binding = &context.case_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    let bytes = generated_local("__bytes");
    let limits = generated_local("__limits");
    let stage = generated_local("__stage");
    let usage = generated_local("__usage");
    let view = generated_local("__view");
    let work = generated_local("__work");
    let root = generated_local("__root");
    let header = generated_local("__header");
    let candidate = generated_local("__candidate");
    let error = generated_local("__error");
    let count = generated_local("__count");
    let body_extent = generated_local("__body_extent");
    let copies = generated_local("__copies");
    let materialization = generated_local("__materialization");
    let amount = generated_local("__amount");
    let typed = generated_local("__typed");
    let base_typed = generated_local("__base_typed");
    let requested = generated_local("__requested");
    let publication = generated_local("__publication");
    let words = generated_local("__words");
    let ledger = generated_local("__ledger");
    quote! {
        impl #name {
            /// Read a complete canonical envelope with a direct fixed-width sequence body.
            ///
            /// # Errors
            /// Returns the first canonical, header, sequence, patch or resource refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::read")), ret)]
            pub fn read(bytes: &[u8], limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredReadError> {
                let #bytes = bytes;
                let #limits = limits;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(&#wire::EVIDENCE_CELL, &#evidence_spec_binding);
                let mut #stage = ::pn_envelope::__private::Stage::Prerequisites;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Input);
                if #bytes.len() > #limits.input_bytes {
                    return Err(::pn_envelope::DeclaredReadError::Resource(::pn_envelope::__private::ResourceFailure::Limit));
                }
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Canonical);
                let mut #usage = ::pn_envelope::__private::pn_cbor_serde::decode::CanonicalUsage::default();
                let #view = ::pn_envelope::__private::pn_cbor_serde::decode::view::validate_view(#bytes, #limits.canonical_allocation_bytes, &mut #usage)
                    .map_err(::pn_envelope::DeclaredReadError::Canonical)?;
                let mut #work = ::pn_envelope::__private::PredicateWork::with_scratch(#limits.validation_work, #limits.depth, #limits.scratch_bytes);
                #work.charge_field(#bytes.len())?;
                let #root = #view.root().unwrap_or_else(|_| unreachable!("validated root"));
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Header);
                let #header = ::pn_envelope::__private::declared_header_with_work(#root, #namespace_binding.as_str(), #major,
                    #case_binding.stamp.minor(), #stamp_relation, &mut #work)?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Minor);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Shape);
                let #candidate = ::pn_envelope::__private::borrowed_sequence::<#width>(#header.body, #nonempty, 0, &mut #work)
                    .map_err(|#error| match #error {
                        ::pn_envelope::__private::RowCheckError::Fields(cause) => ::pn_envelope::DeclaredReadError::Fields(cause),
                        ::pn_envelope::__private::RowCheckError::Resource(cause) => ::pn_envelope::DeclaredReadError::Resource(cause),
                    })?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Instance);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Patch);
                if !::pn_envelope::__private::exact_stamp(#header.stamp, #case_binding.stamp) {
                    return Err(::pn_envelope::DeclaredReadError::Patch(#header.stamp));
                }
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_membership(#bytes, &#limits, &#wire::EVIDENCE_CELL);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Materialize);
                let #count = #candidate.len();
                let #body_extent = #header.body.range().1 - #header.body.range().0;
                let #copies = #count.checked_mul(#width).ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #materialization = #body_extent.checked_add(#count).and_then(|#amount| #amount.checked_add(#copies))
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                #work.charge_field(#materialization)?;
                let #typed = ::core::mem::size_of::<#accounting>();
                let #base_typed = #typed.checked_add(::pn_envelope::__private::shared_owner_size())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #requested = #count.checked_mul(::core::mem::size_of::<[u8; #width]>())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                if #base_typed.checked_add(#requested).ok_or(::pn_envelope::__private::ResourceFailure::Representation)? > #limits.typed_bytes
                    || #bytes.len() > #limits.output_bytes {
                    return Err(::pn_envelope::DeclaredReadError::Resource(::pn_envelope::__private::ResourceFailure::Limit));
                }
                let (#publication, #words) = ::pn_envelope::__private::Publication::retained_with_in(
                    #bytes, #typed, &#limits, #work.ledger(),
                    |#ledger| -> ::core::result::Result<_, ::pn_envelope::DeclaredReadError> {
                        ::pn_envelope::__private::materialize_sequence::<#width>(#candidate, #ledger, #base_typed, #limits.typed_bytes)
                            .map_err(::pn_envelope::DeclaredReadError::Resource)
                    },
                )?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Sealed);
                #[cfg(all(debug_assertions, not(doc)))] {
                    ::pn_envelope::__private::assert_declared_pair(#major, #header.stamp, #stamp_relation);
                    ::pn_envelope::__private::assert_exact_stamp(#header.stamp, #case_binding.stamp);
                }
                let _ = #stage;
                Ok(Self { #field: #words, __case: #case_binding.case, __version: #header.stamp, __publication: #publication,
                    #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: #limits })
            }
        }
    }
}

// Justified: the map reader emits one ordered stage path whose local bindings must remain hygienic together.
#[allow(clippy::too_many_lines)]
fn emit_map_reading(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let field = &context.members[0].ident;
    let Kind::Maps(key, value) = &context.members[0].kind else {
        unreachable!("map emitter has map kind")
    };
    let owner = &context.settings.owner;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let namespace_binding = &context.namespace_binding;
    let case_binding = &context.case_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let bytes = generated_local("__bytes");
    let limits = generated_local("__limits");
    let stage = generated_local("__stage");
    let usage = generated_local("__usage");
    let view = generated_local("__view");
    let work = generated_local("__work");
    let root = generated_local("__root");
    let header = generated_local("__header");
    let candidate = generated_local("__candidate");
    let error = generated_local("__error");
    let count = generated_local("__count");
    let body_extent = generated_local("__body_extent");
    let cells = generated_local("__cells");
    let copies = generated_local("__copies");
    let materialization = generated_local("__materialization");
    let amount = generated_local("__amount");
    let typed = generated_local("__typed");
    let base_typed = generated_local("__base_typed");
    let requested = generated_local("__requested");
    let publication = generated_local("__publication");
    let entries = generated_local("__entries");
    let ledger = generated_local("__ledger");
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    quote! {
        impl #name {
            /// Read a complete canonical envelope with a direct fixed-width byte map body.
            ///
            /// # Errors
            /// Returns the first canonical, header, map-shape, patch or resource refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::read")), ret)]
            pub fn read(bytes: &[u8], limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredReadError> {
                let #bytes = bytes;
                let #limits = limits;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(&#wire::EVIDENCE_CELL, &#evidence_spec_binding);
                let mut #stage = ::pn_envelope::__private::Stage::Prerequisites;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Input);
                if #bytes.len() > #limits.input_bytes {
                    return Err(::pn_envelope::DeclaredReadError::Resource(::pn_envelope::__private::ResourceFailure::Limit));
                }
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Canonical);
                let mut #usage = ::pn_envelope::__private::pn_cbor_serde::decode::CanonicalUsage::default();
                let #view = ::pn_envelope::__private::pn_cbor_serde::decode::view::validate_view(#bytes, #limits.canonical_allocation_bytes, &mut #usage)
                    .map_err(::pn_envelope::DeclaredReadError::Canonical)?;
                let mut #work = ::pn_envelope::__private::PredicateWork::with_scratch(#limits.validation_work, #limits.depth, #limits.scratch_bytes);
                #work.charge_field(#bytes.len())?;
                let #root = #view.root().unwrap_or_else(|_| unreachable!("validated root"));
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Header);
                let #header = ::pn_envelope::__private::declared_header_with_work(#root, #namespace_binding.as_str(), #major,
                    #case_binding.stamp.minor(), #stamp_relation, &mut #work)?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Minor);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Shape);
                let #candidate = ::pn_envelope::__private::borrowed_byte_map::<#key, #value>(#header.body, 0, &mut #work)
                    .map_err(|#error| match #error {
                        ::pn_envelope::__private::RowCheckError::Fields(cause) => ::pn_envelope::DeclaredReadError::Fields(cause),
                        ::pn_envelope::__private::RowCheckError::Resource(cause) => ::pn_envelope::DeclaredReadError::Resource(cause),
                    })?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Instance);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Patch);
                if !::pn_envelope::__private::exact_stamp(#header.stamp, #case_binding.stamp) {
                    return Err(::pn_envelope::DeclaredReadError::Patch(#header.stamp));
                }
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_membership(#bytes, &#limits, &#wire::EVIDENCE_CELL);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Materialize);
                let #count = <usize as ::core::convert::TryFrom<u64>>::try_from(#header.body.head().unwrap_or_else(|_| unreachable!("validated map head")).argument)
                    .map_err(|_| ::pn_envelope::__private::ResourceFailure::Representation)?;
                let #body_extent = #header.body.range().1 - #header.body.range().0;
                let #cells = #count.checked_mul(2).ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #copies = #count.checked_mul(#key.checked_add(#value).ok_or(::pn_envelope::__private::ResourceFailure::Representation)?)
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #materialization = #body_extent.checked_add(#cells).and_then(|#amount| #amount.checked_add(#copies))
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                #work.charge_field(#materialization)?;
                let #typed = ::core::mem::size_of::<#accounting>();
                let #base_typed = #typed.checked_add(::pn_envelope::__private::shared_owner_size())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                let #requested = #count.checked_mul(::core::mem::size_of::<([u8; #key], [u8; #value])>())
                    .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
                if #base_typed.checked_add(#requested).ok_or(::pn_envelope::__private::ResourceFailure::Representation)? > #limits.typed_bytes
                    || #bytes.len() > #limits.output_bytes {
                    return Err(::pn_envelope::DeclaredReadError::Resource(::pn_envelope::__private::ResourceFailure::Limit));
                }
                let (#publication, #entries) = ::pn_envelope::__private::Publication::retained_with_in(
                    #bytes, #typed, &#limits, #work.ledger(),
                    |#ledger| -> ::core::result::Result<_, ::pn_envelope::DeclaredReadError> {
                        ::pn_envelope::__private::materialize_byte_map::<#key, #value>(#candidate, #ledger, #base_typed, #limits.typed_bytes)
                            .map_err(::pn_envelope::DeclaredReadError::Resource)
                    },
                )?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Sealed);
                #[cfg(all(debug_assertions, not(doc)))] {
                    ::pn_envelope::__private::assert_declared_pair(#major, #header.stamp, #stamp_relation);
                    ::pn_envelope::__private::assert_exact_stamp(#header.stamp, #case_binding.stamp);
                }
                let _ = #stage;
                Ok(Self { #field: #entries, __case: #case_binding.case, __version: #header.stamp, __publication: #publication,
                    #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: #limits })
            }
        }
    }
}

fn emit_rows_reading_finish(context: &EnvelopeContext) -> TokenStream {
    let field = &context.members[0].ident;
    let wire = &context.wire;
    let accounting = &context.accounting;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let case_binding = &context.case_binding;
    let name_cell = context
        .settings
        .name_role
        .as_ref()
        .map(|_| quote!(__pn_name: ::pn_envelope::__private::NameCell::new(),));
    let bytes = generated_local("__bytes");
    let limits = generated_local("__limits");
    let stage = generated_local("__stage");
    let work = generated_local("__work");
    let header = generated_local("__header");
    let rows = generated_local("__rows");
    let body_extent = generated_local("__body_extent");
    let row_count = generated_local("__row_count");
    let traversal = generated_local("__traversal");
    let typed = generated_local("__typed");
    let base_typed = generated_local("__base_typed");
    let publication = generated_local("__publication");
    quote! {
        #[cfg(all(debug_assertions, not(doc)))]
        ::pn_envelope::__private::assert_envelope_membership(#bytes, &#limits, &#wire::EVIDENCE_CELL);
        #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Materialize);
        let #body_extent = #header.body.range().1 - #header.body.range().0;
        let #row_count = <usize as ::core::convert::TryFrom<u64>>::try_from(#header.body.head().unwrap_or_else(|_| ::core::unreachable!("validated body head")).argument)
            .map_err(|_| ::pn_envelope::__private::ResourceFailure::Representation)?;
        let #traversal = #row_count.checked_mul(::pn_envelope::__private::ROW_TRAVERSAL_WORK).and_then(|cells| #body_extent.checked_add(cells))
            .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
        #work.charge_field(#traversal)?;
        let #typed = ::core::mem::size_of::<#accounting>();
        let #base_typed = #typed.checked_add(::pn_envelope::__private::shared_owner_size())
            .ok_or(::pn_envelope::__private::ResourceFailure::Representation)?;
        let (#publication, #field) = ::pn_envelope::__private::Publication::retained_with_in(
            #bytes, #typed, &#limits, #work.ledger(),
            |ledger| -> ::core::result::Result<_, ::pn_envelope::DeclaredReadError> {
                ::pn_envelope::__private::materialize_reference_pairs(#rows, ledger, #base_typed, #limits.typed_bytes)
                    .map_err(::pn_envelope::DeclaredReadError::Resource)
            },
        )?;
        #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Sealed);
        #[cfg(all(debug_assertions, not(doc)))] {
            ::pn_envelope::__private::assert_declared_pair(#major, #header.stamp, #stamp_relation);
            ::pn_envelope::__private::assert_exact_stamp(#header.stamp, #case_binding.stamp);
        }
        let _ = #stage;
        ::core::result::Result::Ok(Self {
            #field, __case: #case_binding.case, __version: #header.stamp,
            __publication: #publication, #name_cell #[cfg(all(debug_assertions, not(doc)))] __limits: #limits,
        })
    }
}

fn emit_rows_reading(context: &EnvelopeContext) -> TokenStream {
    let name = &context.input.ident;
    let rule = context
        .rule
        .as_ref()
        .unwrap_or_else(|| unreachable!("rows emitter has one parsed rule"));
    let check = &rule.check;
    let owner = &context.settings.owner;
    let wire = &context.wire;
    let major = context.settings.major;
    let stamp_relation = &context.settings.stamp_relation;
    let namespace_binding = &context.namespace_binding;
    let case_binding = &context.case_binding;
    let evidence_spec_binding = &context.evidence_spec_binding;
    let bytes = generated_local("__bytes");
    let limits = generated_local("__limits");
    let stage = generated_local("__stage");
    let usage = generated_local("__usage");
    let view = generated_local("__view");
    let work = generated_local("__work");
    let root = generated_local("__root");
    let header = generated_local("__header");
    let rows = generated_local("__rows");
    let accepted = generated_local("__accepted");
    let finish = emit_rows_reading_finish(context);
    quote! {
        impl #name {
            /// Read one complete canonical envelope with a direct pair-array body.
            ///
            /// # Errors
            /// Returns the first resource, canonical, header, pair, body, predicate or patch refusal.
            #[::pn_envelope::__private::tracing::instrument(name = "rule:observe:spans", fields(execution_owner = #owner, claim_owner = "PEERNETWORK", claim_label = "rule:observe:spans", source_item = ::core::concat!(::core::stringify!(#name), "::read")), ret)]
            pub fn read(bytes: &[u8], limits: ::pn_envelope::__private::InstanceLimits)
                -> ::core::result::Result<Self, ::pn_envelope::DeclaredReadError>
            {
                let #bytes = bytes;
                let #limits = limits;
                #[cfg(all(debug_assertions, not(doc)))]
                ::pn_envelope::__private::assert_envelope_evidence(&#wire::EVIDENCE_CELL, &#evidence_spec_binding);
                let mut #stage = ::pn_envelope::__private::Stage::Prerequisites;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Input);
                if #bytes.len() > #limits.input_bytes {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Resource(::pn_envelope::__private::ResourceFailure::Limit));
                }
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Canonical);
                let mut #usage = ::pn_envelope::__private::pn_cbor_serde::decode::CanonicalUsage::default();
                let #view = ::pn_envelope::__private::pn_cbor_serde::decode::view::validate_view(#bytes, #limits.canonical_allocation_bytes, &mut #usage)
                    .map_err(::pn_envelope::DeclaredReadError::Canonical)?;
                let mut #work = ::pn_envelope::__private::PredicateWork::with_scratch(
                    #limits.validation_work, #limits.depth, #limits.scratch_bytes,
                );
                #work.charge_field(#bytes.len())?;
                let #root = #view.root().unwrap_or_else(|_| ::core::unreachable!("complete canonical validation gives one root"));
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Header);
                let #header = ::pn_envelope::__private::declared_header_with_work(
                    #root, #namespace_binding.as_str(), #major, #case_binding.stamp.minor(), #stamp_relation, &mut #work,
                )?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Minor);
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Shape);
                let #rows = ::pn_envelope::__private::borrowed_reference_pairs(#header.body, 0, &mut #work)
                    .map_err(|error| match error {
                        ::pn_envelope::__private::RowCheckError::Fields(cause) => ::pn_envelope::DeclaredReadError::Fields(cause),
                        ::pn_envelope::__private::RowCheckError::Resource(cause) => ::pn_envelope::DeclaredReadError::Resource(cause),
                    })?;
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Instance);
                let #accepted = #check(#rows, &mut #work).map_err(|cause| {
                    ::pn_envelope::DeclaredReadError::Fields(::pn_envelope::__private::FieldError::Predicate { rule: 0, cause })
                })?;
                if !#accepted {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Fields(
                        ::pn_envelope::__private::FieldError::Rule(::pn_envelope::__private::RuleCause {
                            rule: 0, offset: ::core::option::Option::Some(#header.body.range().0),
                        })
                    ));
                }
                #stage = ::pn_envelope::__private::advance_declared(#stage, ::pn_envelope::__private::Stage::Patch);
                if !::pn_envelope::__private::exact_stamp(#header.stamp, #case_binding.stamp) {
                    return ::core::result::Result::Err(::pn_envelope::DeclaredReadError::Patch(#header.stamp));
                }
                #finish
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{expand_checked, parse_member, sequence_kind};
    use quote::quote;
    use syn::parse::Parser;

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

    fn sequence_refusal(source: proc_macro2::TokenStream) -> String {
        let syn::Meta::List(list) = syn::parse2(source).expect("sequence syntax") else {
            panic!("sequence list")
        };
        match sequence_kind(&list) {
            Ok(_) => panic!("sequence setting accepted"),
            Err(error) => error.to_string(),
        }
    }

    fn sequence_field_refusal(source: proc_macro2::TokenStream) -> String {
        let field = syn::Field::parse_named.parse2(source).expect("field syntax");
        match parse_member(field, true) {
            Ok(_) => panic!("sequence field accepted"),
            Err(error) => error.to_string(),
        }
    }

    /// ´test:unit:flat-sequence-declaration-diagnostics´
    #[test]
    fn flat_sequence_declaration_diagnostics() {
        for (source, message) in [
            (
                quote!(sequence(
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence requires cell",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence requires order",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence requires distinct",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = false,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence requires distinct = true",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence requires nonempty",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = false
                )),
                "document sequence requires rule",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = descending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence supports only ascending_bytes order",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = "ascending_bytes",
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence order must be ascending_bytes",
            ),
        ] {
            assert_eq!(sequence_refusal(source), message);
        }
    }

    /// ´test:unit:flat-sequence-cell-diagnostics´
    #[test]
    fn flat_sequence_cell_diagnostics() {
        for (source, message) in [
            (
                quote!(sequence(
                    cell = integer,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence cell must be bytes(width = N) or reference",
            ),
            (
                quote!(sequence(
                    cell = bytes(),
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence bytes cell requires width",
            ),
            (
                quote!(sequence(
                    cell = bytes(width = 1, width = 2),
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence bytes cell requires exactly one width",
            ),
            (
                quote!(sequence(
                    cell = bytes(size = 32),
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence bytes cell requires width",
            ),
            (
                quote!(sequence(
                    cell = bytes(width = "32"),
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence width must be an unsuffixed integer literal",
            ),
            (
                quote!(sequence(
                    cell = bytes(width = 32u32),
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence width must be unsuffixed",
            ),
            (
                quote!(sequence(
                    cell = bytes(width = 18446744073709551616),
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence width exceeds the macro host",
            ),
        ] {
            assert_eq!(sequence_refusal(source), message);
        }
    }

    /// ´test:unit:flat-sequence-repeated-setting-diagnostics´
    #[test]
    fn flat_sequence_repeated_setting_diagnostics() {
        for (source, message) in [
            (
                quote!(sequence(
                    cell = reference,
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence repeats cell",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence repeats order",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence repeats distinct or nonempty",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    nonempty = false,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence repeats distinct or nonempty",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = "true",
                    nonempty = true,
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence distinct and nonempty require boolean literals",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences",
                    rule = "rule:xchg:document-sequences"
                )),
                "document sequence repeats rule",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = 1
                )),
                "document sequence rule must be a label string",
            ),
            (
                quote!(sequence(
                    cell = reference,
                    order = ascending_bytes,
                    distinct = true,
                    nonempty = true,
                    rule = "rule:xchg:document-sequences",
                    extra = true
                )),
                "document sequence has an unsupported setting",
            ),
        ] {
            assert_eq!(sequence_refusal(source), message);
        }
    }

    /// ´test:unit:flat-sequence-field-diagnostics´
    #[test]
    fn flat_sequence_field_diagnostics() {
        assert_eq!(
            refusal(quote!(
                struct Doc {
                    #[field(key = 1, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))]
                    words: Vec<[u8; 32]>,
                }
            )),
            "document sequence requires envelope complete-body placement",
        );
        for (field, message) in [
            (
                quote!(#[field(body = 0, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; 32]>),
                "document sequence requires envelope complete-body placement",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; 31]>),
                "document sequence field width disagrees with declared cell",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<u8>),
                "document sequence requires Vec<[u8; N]>",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u16; 32]>),
                "document sequence requires u8 array elements",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[&u8; 32]>),
                "document sequence requires u8 array elements",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; WIDTH]>),
                "document sequence array width requires an unsuffixed integer literal",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; 18446744073709551616]>),
                "document sequence array width exceeds the macro host",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; 32usize]>),
                "document sequence array width requires an unsuffixed integer literal",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"), rows(arrays, cells(reference, reference)))] words: Vec<[u8; 32]>),
                "document field cannot combine rows and sequence",
            ),
            (
                quote!(#[field(body, reference, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; 32]>),
                "document sequence cannot combine scalar field settings",
            ),
            (
                quote!(#[field(body, sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"), sequence(cell = reference, order = ascending_bytes, distinct = true, nonempty = true, rule = "rule:xchg:document-sequences"))] words: Vec<[u8; 32]>),
                "document field repeats sequence",
            ),
        ] {
            assert_eq!(sequence_field_refusal(field), message);
        }
    }

    /// ´test:unit:structural-document-refuses-byte-maps´
    #[test]
    fn structural_document_refuses_byte_maps() {
        assert_eq!(
            refusal(quote!(
                struct Doc {
                    #[field(body, rows(maps, cells(bytes(width = 32), bytes(width = 32))))]
                    entries: Vec<([u8; 32], [u8; 32])>,
                }
            )),
            "document Maps require envelope complete-body placement"
        );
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
