//! Parsing and expansion of the codec-only attribute.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote};
use syn::ext::IdentExt;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Data, DeriveInput, Expr, ExprLit, Fields, GenericParam, Lit, Meta, Path, Token, Type, parse::Parser,
    spanned::Spanned,
};

struct Settings {
    mode: &'static str,
    repr: &'static str,
    none: &'static str,
}

fn parse_settings(args: TokenStream) -> syn::Result<Settings> {
    let entries = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(args)?;
    let mut mode = None;
    let mut repr = None;
    let mut none = None;
    for entry in entries {
        let Meta::NameValue(pair) = entry else {
            return Err(syn::Error::new_spanned(
                entry,
                "cbor attribute requires mode, repr, and none string settings",
            ));
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(value), ..
        }) = pair.value
        else {
            return Err(syn::Error::new_spanned(
                pair,
                "cbor attribute settings must be string literals",
            ));
        };
        let slot = if pair.path.is_ident("mode") {
            &mut mode
        } else if pair.path.is_ident("repr") {
            &mut repr
        } else if pair.path.is_ident("none") {
            &mut none
        } else {
            return Err(syn::Error::new_spanned(pair.path, "cbor attribute has an unknown setting"));
        };
        if slot.replace(value.value()).is_some() {
            return Err(syn::Error::new_spanned(value, "cbor attribute repeats a setting"));
        }
    }
    let mode = match mode.as_deref() {
        Some("canonical") => "Canonical",
        Some("general") => "General",
        Some(_) => {
            return Err(syn::Error::new(
                Span::call_site(),
                "cbor attribute mode must be canonical or general",
            ));
        }
        None => return Err(syn::Error::new(Span::call_site(), "cbor attribute requires mode")),
    };
    let repr = match repr.as_deref() {
        Some("array") => "Array",
        Some("map") => "Map",
        Some(_) => return Err(syn::Error::new(Span::call_site(), "cbor attribute repr must be array or map")),
        None => return Err(syn::Error::new(Span::call_site(), "cbor attribute requires repr")),
    };
    let none = match none.as_deref() {
        Some("explicit") => "Explicit",
        Some("omit") => "Omit",
        Some(_) => {
            return Err(syn::Error::new(
                Span::call_site(),
                "cbor attribute none must be explicit or omit",
            ));
        }
        None => return Err(syn::Error::new(Span::call_site(), "cbor attribute requires none")),
    };
    Ok(Settings { mode, repr, none })
}

fn reject_serde_meta(meta: &Meta) -> syn::Result<()> {
    if meta.path().is_ident("serde") {
        let customization = match meta {
            Meta::List(list) => list.tokens.to_string(),
            _ => meta.to_token_stream().to_string(),
        };
        return Err(syn::Error::new_spanned(
            meta,
            format!("cbor attribute does not support serde customization `{customization}`"),
        ));
    }
    if let Meta::List(list) = meta
        && list.path.is_ident("cfg_attr")
    {
        let entries = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
        for entry in entries {
            reject_serde_meta(&entry)?;
        }
    }
    Ok(())
}

fn reject_serde(attrs: &[Attribute]) -> syn::Result<()> {
    for attr in attrs {
        reject_serde_meta(&attr.meta)?;
    }
    Ok(())
}

fn reject_cfg_meta(meta: &Meta) -> syn::Result<()> {
    if meta.path().is_ident("cfg") {
        return Err(syn::Error::new_spanned(
            meta,
            "cbor attribute cannot determine a member or variant behind #[cfg]",
        ));
    }
    if let Meta::List(list) = meta
        && list.path.is_ident("cfg_attr")
    {
        let entries = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
        for entry in entries {
            reject_cfg_meta(&entry)?;
        }
    }
    Ok(())
}

fn reject_cfg(attrs: &[Attribute]) -> syn::Result<()> {
    for attr in attrs {
        reject_cfg_meta(&attr.meta)?;
    }
    Ok(())
}

fn require_derives(attrs: &[Attribute]) -> syn::Result<()> {
    let mut serialize = false;
    let mut deserialize = false;
    for attr in attrs {
        if attr.path().is_ident("derive") {
            let paths = attr.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)?;
            for path in paths {
                serialize |= path.segments.last().is_some_and(|segment| segment.ident == "Serialize");
                deserialize |= path.segments.last().is_some_and(|segment| segment.ident == "Deserialize");
            }
        }
    }
    if serialize && deserialize {
        Ok(())
    } else {
        Err(syn::Error::new(
            Span::call_site(),
            "cbor attribute requires serde Serialize and Deserialize derives",
        ))
    }
}

#[derive(Clone, PartialEq, Eq)]
enum WireKey {
    Unsigned(u64),
    Text(String),
}

impl WireKey {
    fn tokens(&self) -> TokenStream {
        match self {
            Self::Unsigned(value) => quote!(::pn_cbor_serde::Key::Unsigned(#value)),
            Self::Text(value) => quote!(::pn_cbor_serde::Key::Text(#value)),
        }
    }

    fn encoded(&self) -> Vec<u8> {
        match self {
            Self::Unsigned(value) => {
                let mut output = Vec::new();
                let (marker, bytes) = if *value < 24 {
                    (value.to_be_bytes()[7], 0)
                } else if *value <= u8::MAX.into() {
                    (24, 1)
                } else if *value <= u16::MAX.into() {
                    (25, 2)
                } else if *value <= u32::MAX.into() {
                    (26, 4)
                } else {
                    (27, 8)
                };
                output.push(marker);
                output.extend_from_slice(&value.to_be_bytes()[8 - bytes..]);
                output
            }
            Self::Text(value) => {
                let bytes = value.as_bytes();
                let len = bytes.len() as u64;
                let mut output = Self::Unsigned(len).encoded();
                output[0] |= 0x60;
                output.extend_from_slice(bytes);
                output
            }
        }
    }
}

fn field_key(attrs: &mut Vec<Attribute>, repr: &str, default: &str) -> syn::Result<WireKey> {
    let mut key = None;
    let mut kept = Vec::new();
    for attr in attrs.drain(..) {
        if !attr.path().is_ident("field") {
            kept.push(attr);
            continue;
        }
        if repr != "Map" {
            return Err(syn::Error::new_spanned(attr, "cbor field key requires repr = \"map\""));
        }
        if key.is_some() {
            return Err(syn::Error::new_spanned(attr, "cbor field key is repeated"));
        }
        let pair = attr.parse_args::<Meta>()?;
        let Meta::NameValue(pair) = pair else {
            return Err(syn::Error::new_spanned(
                attr,
                "cbor field requires key = unsigned integer or text",
            ));
        };
        if !pair.path.is_ident("key") {
            return Err(syn::Error::new_spanned(pair.path, "cbor field accepts only key"));
        }
        let Expr::Lit(ExprLit { lit, .. }) = pair.value else {
            return Err(syn::Error::new_spanned(pair.value, "cbor field key must be a literal"));
        };
        key = Some(match lit {
            Lit::Int(value) => WireKey::Unsigned(value.base10_parse()?),
            Lit::Str(value) => WireKey::Text(value.value()),
            _ => {
                return Err(syn::Error::new_spanned(
                    lit,
                    "cbor field key must be unsigned integer or text",
                ));
            }
        });
    }
    *attrs = kept;
    Ok(key.unwrap_or_else(|| WireKey::Text(default.to_owned())))
}

fn option_shape(ty: &Type) -> Option<bool> {
    let Type::Path(path) = ty else { return None };
    if path.qself.is_some() || path.path.segments.len() != 1 {
        return None;
    }
    let name = path.path.segments[0].ident.to_string();
    if name == "Option" {
        return Some(true);
    }
    if [
        "bool", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64", "String",
        "Vec",
    ]
    .contains(&name.as_str())
    {
        return Some(false);
    }
    None
}

fn child_method(ident: &syn::Ident, ty: &Type) -> TokenStream {
    quote! {
        #[doc(hidden)]
        fn #ident() -> ::pn_cbor_serde::Profile {
            <#ty as ::pn_cbor_serde::CodecProfile>::PROFILE
        }
    }
}

fn member_layout(
    fields: &mut syn::FieldsNamed,
    settings: &Settings,
    prefix: &str,
    methods: &mut Vec<TokenStream>,
) -> syn::Result<TokenStream> {
    let mut members = Vec::new();
    let mut prior: Option<Vec<u8>> = None;
    let mut seen = Vec::new();
    let mut omitted_tail = false;
    for (index, field) in fields.named.iter_mut().enumerate() {
        reject_serde(&field.attrs)?;
        reject_cfg(&field.attrs)?;
        let name = field
            .ident
            .as_ref()
            .ok_or_else(|| syn::Error::new(field.span(), "cbor attribute requires named fields"))?
            .unraw()
            .to_string();
        let key = field_key(&mut field.attrs, settings.repr, &name)?;
        let child = format_ident!("__cbor_child_{prefix}_{index}");
        let ty = &field.ty;
        methods.push(child_method(&child, ty));
        if settings.repr == "Map" {
            let encoded = key.encoded();
            if seen.contains(&key) {
                return Err(syn::Error::new_spanned(field, "cbor attribute has a duplicate map key"));
            }
            seen.push(key.clone());
            if let Some(previous) = &prior
                && settings.mode == "Canonical"
                && previous > &encoded
            {
                return Err(syn::Error::new_spanned(
                    field,
                    "cbor attribute map keys are not in canonical encoded order",
                ));
            }
            prior = Some(encoded);
        } else if settings.none == "Omit" {
            match option_shape(ty) {
                Some(true) => omitted_tail = true,
                Some(false) if omitted_tail => {
                    return Err(syn::Error::new_spanned(
                        field,
                        "cbor attribute array has a required member after an optional member",
                    ));
                }
                Some(false) => {}
                None => {
                    return Err(syn::Error::new_spanned(
                        field,
                        "cbor attribute cannot determine optional member shape in an omitting array",
                    ));
                }
            }
        }
        let key = key.tokens();
        members.push(quote!(::pn_cbor_serde::Member::new(#name, #key, Self::#child)));
    }
    Ok(quote!(::pn_cbor_serde::Layout::Struct(&[#(#members),*])))
}

fn tuple_layout(fields: &mut syn::FieldsUnnamed, prefix: &str, methods: &mut Vec<TokenStream>) -> syn::Result<TokenStream> {
    let mut children = Vec::new();
    for (index, field) in fields.unnamed.iter_mut().enumerate() {
        reject_serde(&field.attrs)?;
        reject_cfg(&field.attrs)?;
        if field.attrs.iter().any(|attr| attr.path().is_ident("field")) {
            return Err(syn::Error::new_spanned(field, "cbor field key requires a named map member"));
        }
        let child = format_ident!("__cbor_child_{prefix}_{index}");
        methods.push(child_method(&child, &field.ty));
        children.push(quote!(Self::#child as ::pn_cbor_serde::ChildProfile));
    }
    Ok(if children.len() == 1 {
        let child = &children[0];
        quote!(::pn_cbor_serde::Layout::Newtype(#child))
    } else {
        quote!(::pn_cbor_serde::Layout::Tuple(&[#(#children),*]))
    })
}

fn expand_impl(args: TokenStream, item: &mut DeriveInput) -> syn::Result<TokenStream> {
    let settings = parse_settings(args)?;
    reject_serde(&item.attrs)?;
    require_derives(&item.attrs)?;
    let mut methods = Vec::new();
    let layout = match &mut item.data {
        Data::Struct(data) => match &mut data.fields {
            Fields::Named(fields) => member_layout(fields, &settings, "s", &mut methods)?,
            Fields::Unnamed(fields) => tuple_layout(fields, "s", &mut methods)?,
            Fields::Unit => quote!(::pn_cbor_serde::Layout::Unit),
        },
        Data::Enum(data) => {
            let mut variants = Vec::new();
            for (index, variant) in data.variants.iter_mut().enumerate() {
                reject_serde(&variant.attrs)?;
                reject_cfg(&variant.attrs)?;
                let name = variant.ident.unraw().to_string();
                let variant_settings = Settings {
                    mode: settings.mode,
                    repr: "Array",
                    none: settings.none,
                };
                let layout = match &mut variant.fields {
                    Fields::Named(fields) => member_layout(fields, &variant_settings, &format!("v{index}"), &mut methods)?,
                    Fields::Unnamed(fields) => tuple_layout(fields, &format!("v{index}"), &mut methods)?,
                    Fields::Unit => quote!(::pn_cbor_serde::Layout::Unit),
                };
                let index =
                    u32::try_from(index).map_err(|_| syn::Error::new(variant.span(), "cbor attribute has too many variants"))?;
                variants.push(quote!(::pn_cbor_serde::Variant::new(#name, #index, &#layout)));
            }
            quote!(::pn_cbor_serde::Layout::Enum(&[#(#variants),*]))
        }
        Data::Union(data) => {
            return Err(syn::Error::new_spanned(
                data.union_token,
                "cbor attribute does not support unions",
            ));
        }
    };
    let name = &item.ident;
    let mode = format_ident!("{}", settings.mode);
    let repr = format_ident!("{}", settings.repr);
    let none = format_ident!("{}", settings.none);
    let mut generics = item.generics.clone();
    for parameter in &mut generics.params {
        if let GenericParam::Type(ty) = parameter {
            ty.bounds.push(syn::parse_quote!(::pn_cbor_serde::CodecProfile));
        }
    }
    let (impl_generics, type_generics, where_clause) = generics.split_for_impl();
    let output = quote! {
        #item
        impl #impl_generics #name #type_generics #where_clause {
            #(#methods)*
        }
        impl #impl_generics ::pn_cbor_serde::CodecProfile for #name #type_generics #where_clause {
            const PROFILE: ::pn_cbor_serde::Profile = {
                // An invalid const is a compile error when a concrete implementation is used.
                match ::pn_cbor_serde::Profile::declared(
                    ::pn_cbor_serde::Mode::#mode,
                    ::pn_cbor_serde::Repr::#repr,
                    ::pn_cbor_serde::NonePolicy::#none,
                    &#layout,
                ) {
                    ::core::option::Option::Some(profile) => profile,
                    ::core::option::Option::None => ::core::panic!("cbor attribute produced an inconsistent layout"),
                }
            };
        }
    };
    Ok(output)
}

pub(crate) fn expand(args: TokenStream, item: TokenStream) -> TokenStream {
    match syn::parse2::<DeriveInput>(item) {
        Ok(mut input) => match expand_impl(args, &mut input) {
            Ok(output) => output,
            Err(error) => error.to_compile_error(),
        },
        Err(error) => error.to_compile_error(),
    }
}
