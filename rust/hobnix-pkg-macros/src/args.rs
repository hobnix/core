//! `#[derive(Args)]`: the argument schema and the reader of a struct whose named fields are the positional arguments of a command.

use proc_macro2::TokenStream;
use quote::quote;
use syn::{Data, DeriveInput, Error, Expr, Fields, Lit, Meta, Result, Type};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Required,
    Optional,
    Rest,
}

/// The kind of a field by its type, and the type a value is read as (`Option<u32>` and `Vec<u32>` are read as `u32`).
fn kind_of(ty: &Type) -> (Kind, String) {
    let tokens = |value: &dyn quote::ToTokens| quote!(#value).to_string().replace(' ', "");
    if let Type::Path(path) = ty
        && path.qself.is_none()
        && let Some(last) = path.path.segments.last()
        && let syn::PathArguments::AngleBracketed(angle) = &last.arguments
        && let [syn::GenericArgument::Type(inner)] =
            angle.args.iter().collect::<Vec<_>>().as_slice()
    {
        if last.ident == "Option" {
            return (Kind::Optional, tokens(inner));
        }
        if last.ident == "Vec" {
            return (Kind::Rest, tokens(inner));
        }
    }
    (Kind::Required, tokens(ty))
}

/// The text of one line of angle doc comment (`#[doc = "..."]`); `None` for every other attribute.
fn doc_line(attribute: &syn::Attribute) -> Option<String> {
    let Meta::NameValue(pair) = &attribute.meta else {
        return None;
    };
    if !pair.path.is_ident("doc") {
        return None;
    }
    let Expr::Lit(expression) = &pair.value else {
        return None;
    };
    let Lit::Str(text) = &expression.lit else {
        return None;
    };
    Some(text.value().trim().to_owned())
}

/// The doc comment of a field as one line.
fn help_of(attrs: &[syn::Attribute]) -> String {
    let lines: Vec<String> = attrs.iter().filter_map(doc_line).collect();
    lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The schema entry and the read of field number `i`, and its kind; `before` is the kind of the field before it.
fn field(member: &syn::Field, i: usize, before: Kind) -> Result<(TokenStream, TokenStream, Kind)> {
    let Some(ident) = &member.ident else {
        return Err(Error::new_spanned(member, "Args needs named fields"));
    };
    let (kind, type_name) = kind_of(&member.ty);
    if before == Kind::Rest {
        return Err(Error::new_spanned(
            ident,
            "a Vec field takes the rest of the arguments, so it must be the last field",
        ));
    }
    if before == Kind::Optional && kind == Kind::Required {
        return Err(Error::new_spanned(
            ident,
            "a required field cannot come after an Option field",
        ));
    }
    let raw = ident.to_string();
    let name = raw.strip_prefix("r#").unwrap_or(&raw).replace('_', "-");
    let help = help_of(&member.attrs);
    let (variant, read) = match kind {
        Kind::Required => (quote!(Required), quote!(required)),
        Kind::Optional => (quote!(Optional), quote!(optional)),
        Kind::Rest => (quote!(Rest), quote!(rest)),
    };
    let private = quote!(::hobnix_pkg_command::__private);
    Ok((
        quote!(#private::arg(#name, #private::ArgKind::#variant, #type_name, #help)),
        quote!(#ident: #private::#read(argv, #i, #name)?),
        kind,
    ))
}

fn expand_checked(input: TokenStream) -> Result<TokenStream> {
    let derive: DeriveInput = syn::parse2(input)?;
    if !derive.generics.params.is_empty() {
        return Err(Error::new_spanned(
            &derive.generics,
            "Args has no generic parameters",
        ));
    }
    let Data::Struct(data) = &derive.data else {
        return Err(Error::new_spanned(&derive.ident, "Args goes on a struct"));
    };
    let fields = match &data.fields {
        Fields::Named(named) => named.named.iter().collect::<Vec<_>>(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(unnamed) => {
            return Err(Error::new_spanned(
                unnamed,
                "Args needs named fields: the names are the argument names",
            ));
        }
    };
    let private = quote!(::hobnix_pkg_command::__private);
    let (mut specs, mut reads, mut last) = (Vec::new(), Vec::new(), Kind::Required);
    for (i, member) in fields.iter().enumerate() {
        let (spec, read, kind) = field(member, i, last)?;
        last = kind;
        specs.push(spec);
        reads.push(read);
    }
    let ident = &derive.ident;
    let body = if matches!(data.fields, Fields::Unit) {
        quote!(Self)
    } else {
        quote!(Self { #(#reads),* })
    };
    Ok(quote! {
        impl #private::Args for #ident {
            const SPEC: &'static [#private::ArgSpec] = &[#(#specs),*];
            fn parse(argv: &[::std::string::String]) -> ::core::result::Result<Self, #private::Failure> {
                #private::check_count(argv, Self::SPEC)?;
                ::core::result::Result::Ok(#body)
            }
        }
    })
}

pub(crate) fn expand(input: TokenStream) -> TokenStream {
    expand_checked(input).unwrap_or_else(Error::into_compile_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fields_in_order_with_their_kind_and_help() {
        let out = expand(quote! {
            struct A {
                /// the user
                #[doc(hidden)]
                #[other = "not help"]
                user_name: String,
                /// minutes
                ///   watched
                minutes: Option<u32>,
                titles: Vec<String>,
            }
        })
        .to_string();
        assert!(out.contains("arg (\"user-name\" , :: hobnix_pkg_command :: __private :: ArgKind :: Required , \"String\" , \"the user\")"), "{out}");
        assert!(out.contains("\"u32\" , \"minutes watched\""), "{out}");
        assert!(out.contains("rest (argv , 2usize , \"titles\")"), "{out}");
    }

    #[test]
    fn a_unit_struct_is_built_without_braces() {
        let out = expand(quote!(
            struct A;
        ))
        .to_string();
        assert!(out.contains("Result :: Ok (Self)"), "{out}");
    }

    #[test]
    fn refused_input_is_a_compile_error() {
        for (input, want) in [
            (
                quote!(
                    struct A {
                        a: Vec<String>,
                        b: String,
                    }
                ),
                "must be the last field",
            ),
            (
                quote!(
                    struct A {
                        a: Option<String>,
                        b: String,
                    }
                ),
                "cannot come after",
            ),
            (
                quote!(
                    struct A(String);
                ),
                "named fields",
            ),
            (
                quote!(
                    enum A {
                        X,
                    }
                ),
                "goes on a struct",
            ),
            (
                quote!(
                    struct A<T> {
                        a: T,
                    }
                ),
                "no generic",
            ),
        ] {
            let out = expand(input).to_string();
            assert!(
                out.contains("compile_error") && out.contains(want),
                "{want}: {out}"
            );
        }
    }
}
