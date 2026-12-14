//! `#[command(...)]`: keeps the function and adds a hidden `Command` constant beside it, which `commands!` lists.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::Parser;
use syn::spanned::Spanned;
use syn::{Error, FnArg, Ident, ItemFn, LitInt, LitStr, Result, ReturnType, Type};

use crate::text;

/// The name of the constant `#[command]` puts beside the function `ident`; `commands!` names it the same way.
pub(crate) fn const_name(ident: &Ident) -> Ident {
    let name = ident.to_string();
    let name = name.strip_prefix("r#").unwrap_or(&name).to_uppercase();
    format_ident!("__HOBNIX_COMMAND_{}", name, span = ident.span())
}

/// The keys of the attribute.
#[derive(Default)]
struct Options {
    name: Option<String>,
    changes: Option<bool>,
    help: Option<String>,
    help_de: Option<String>,
    topic: Option<String>,
    timeout: Option<u32>,
    sys: Option<String>,
}

fn once<T>(slot: &mut Option<T>, value: T, span: Span, key: &str) -> Result<()> {
    if slot.is_some() {
        return Err(Error::new(span, format!("{key} is given twice")));
    }
    *slot = Some(value);
    Ok(())
}

fn parse_options(attr: TokenStream) -> Result<Options> {
    let mut options = Options::default();
    let parser = syn::meta::parser(|meta| {
        let span = meta.path.span();
        let key = meta
            .path
            .get_ident()
            .map(ToString::to_string)
            .unwrap_or_default();
        match key.as_str() {
            "name" => once(&mut options.name, text::words(&meta.value()?.parse::<LitStr>()?)?, span, "name"),
            "reads" | "changes" => once(&mut options.changes, key == "changes", span, "reads or changes"),
            "help" => once(&mut options.help, text::help(&meta.value()?.parse::<LitStr>()?)?, span, "help"),
            "help_de" => once(&mut options.help_de, text::help(&meta.value()?.parse::<LitStr>()?)?, span, "help_de"),
            "topic" => once(&mut options.topic, text::word(&meta.value()?.parse::<LitStr>()?, "topic")?, span, "topic"),
            "sys" => once(&mut options.sys, text::help(&meta.value()?.parse::<LitStr>()?)?, span, "sys"),
            "timeout" => {
                let lit: LitInt = meta.value()?.parse()?;
                let secs: u32 = lit.base10_parse()?;
                if !(1..=3600).contains(&secs) {
                    return Err(Error::new(lit.span(), "timeout is a number of seconds from 1 to 3600"));
                }
                once(&mut options.timeout, secs, span, "timeout")
            }
            _ => Err(meta.error("unknown key; the keys are name, reads, changes, help, help_de, topic, timeout and sys")),
        }
    });
    parser.parse2(attr)?;
    Ok(options)
}

/// The `Row` constructors of the command's rows.
fn rows(options: &Options) -> Result<Vec<TokenStream>> {
    let missing = |what: &str| Error::new(Span::call_site(), format!("#[command] needs {what}"));
    let changes = options.changes.ok_or_else(|| missing("reads or changes"))?;
    let help = options
        .help
        .as_deref()
        .ok_or_else(|| missing("help = \"...\""))?;
    let access = if changes { "changes" } else { "reads" };
    let timeout = options
        .timeout
        .map(|secs| format!(",timeout:{secs}"))
        .unwrap_or_default();
    let topic = options
        .topic
        .as_ref()
        .map(|topic_name| format!("topic:{topic_name},"))
        .unwrap_or_default();
    let user_flags = format!("{topic}{access}{timeout},proto");
    let help_de = options.help_de.as_deref().unwrap_or("-");
    let mut out =
        vec![quote!(::hobnix_pkg_command::__private::Row::user(#help, #help_de, #user_flags))];
    if let Some(sys) = &options.sys {
        let sys_flags = format!("{access}{timeout},proto");
        out.push(quote!(::hobnix_pkg_command::__private::Row::sys(#sys, #sys_flags)));
    }
    Ok(out)
}

/// The type of the arguments (the second parameter, `()` without one), after checking the signature.
fn args_type(function: &ItemFn) -> Result<Type> {
    let sig = &function.sig;
    if let Some(asyncness) = &sig.asyncness {
        return Err(Error::new_spanned(asyncness, "a command is not async"));
    }
    if !sig.generics.params.is_empty() || sig.generics.where_clause.is_some() {
        return Err(Error::new_spanned(
            &sig.generics,
            "a command has no generic parameters",
        ));
    }
    if let ReturnType::Default = sig.output {
        return Err(Error::new_spanned(
            &sig.ident,
            "a command returns Result<Success, E> with E: Into<Failure>",
        ));
    }
    let typed: Vec<&syn::PatType> = sig
        .inputs
        .iter()
        .map(|input| match input {
            FnArg::Typed(pat) => Ok(pat),
            FnArg::Receiver(receiver) => Err(Error::new_spanned(
                receiver,
                "a command is a function, not a method",
            )),
        })
        .collect::<Result<_>>()?;
    match typed.as_slice() {
        [_] => Ok(syn::parse_quote!(())),
        [_, args] | [_, args, _] => Ok((*args.ty).clone()),
        _ => Err(Error::new(
            sig.paren_token.span.join(),
            "a command takes (ctx: &dyn Ctx), (ctx: &dyn Ctx, args: A) or (ctx: &dyn Ctx, args: A, req: &Request)",
        )),
    }
}

fn expand_checked(attr: TokenStream, function: &ItemFn) -> Result<TokenStream> {
    let options = parse_options(attr)?;
    let words = options
        .name
        .clone()
        .ok_or_else(|| Error::new(Span::call_site(), "#[command] needs name = \"...\""))?;
    let rows = rows(&options)?;
    let args_ty = args_type(function)?;
    let ident = &function.sig.ident;
    let call = match function.sig.inputs.len() {
        1 => quote!(#ident(ctx)),
        2 => quote!(#ident(ctx, args)),
        _ => quote!(#ident(ctx, args, req)),
    };
    let vis = &function.vis;
    let name = const_name(ident);
    let private = quote!(::hobnix_pkg_command::__private);
    Ok(quote! {
        #function
        #[doc(hidden)]
        #vis const #name: #private::Command = #private::Command::new(#words, &[#(#rows),*], <#args_ty as #private::Args>::SPEC, {
            fn call(req: &#private::Request, ctx: &dyn #private::Ctx) -> ::core::result::Result<#private::Success, #private::Failure> {
                let args: #args_ty = #private::parse_for(&req.argv, #words)?;
                let _ = &args;
                ::core::result::Result::map_err(#call, ::core::convert::Into::into)
            }
            call
        });
    })
}

/// The function and its constant, or the function and the error (so the function's own errors still show).
pub(crate) fn expand(attr: TokenStream, item: TokenStream) -> TokenStream {
    let function: ItemFn = match syn::parse2(item.clone()) {
        Ok(function) => function,
        Err(error) => {
            let error = Error::new(error.span(), "#[command] goes on a function");
            return item.into_iter().chain(error.into_compile_error()).collect();
        }
    };
    match expand_checked(attr, &function) {
        Ok(tokens) => tokens,
        Err(error) => {
            let err = error.into_compile_error();
            quote!(#function #err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expanded(attr: TokenStream, item: TokenStream) -> String {
        expand(attr, item).to_string()
    }

    #[test]
    fn makes_the_rows_and_the_constant() {
        let out = expanded(
            quote!(
                name = "status",
                reads,
                help = "show it",
                help_de = "zeigt es",
                topic = "apps",
                timeout = 90,
                sys = "as data"
            ),
            quote!(
                fn status(ctx: &dyn Ctx, args: StatusArgs) -> Result<Success, Failure> {
                    todo()
                }
            ),
        );
        assert!(out.contains("const __HOBNIX_COMMAND_STATUS"), "{out}");
        assert!(
            out.contains("\"topic:apps,reads,timeout:90,proto\""),
            "{out}"
        );
        assert!(
            out.contains("Row :: sys (\"as data\" , \"reads,timeout:90,proto\")"),
            "{out}"
        );
        assert!(out.contains("status (ctx , args)"), "{out}");
    }

    #[test]
    fn without_arguments_the_type_is_unit() {
        let out = expanded(
            quote!(name = "list", changes, help = "x"),
            quote!(
                fn list(ctx: &dyn Ctx) -> Result<Success, Failure> {
                    x
                }
            ),
        );
        assert!(out.contains("< () as"), "{out}");
        assert!(out.contains("\"-\" , \"changes,proto\""), "{out}");
    }

    #[test]
    fn a_refused_key_is_a_compile_error_not_a_panic() {
        let item_fn = quote!(
            fn item_fn(ctx: &dyn Ctx) -> Result<Success, Failure> {
                x
            }
        );
        for (attr, want) in [
            (quote!(reads, help = "x"), "needs name"),
            (quote!(name = "a", help = "x"), "needs reads or changes"),
            (quote!(name = "a", reads), "needs help"),
            (
                quote!(name = "a", reads, changes, help = "x"),
                "given twice",
            ),
            (
                quote!(name = "A", reads, help = "x"),
                "the name must be words",
            ),
            (
                quote!(name = "a", reads, help = "x", timeout = 0),
                "1 to 3600",
            ),
            (
                quote!(name = "a", reads, help = "x", colour = "red"),
                "unknown key",
            ),
        ] {
            let out = expanded(attr, item_fn.clone());
            assert!(
                out.contains("compile_error") && out.contains(want),
                "{want}: {out}"
            );
        }
    }

    #[test]
    fn a_refused_function_is_a_compile_error_not_a_panic() {
        for (item, want) in [
            (
                quote!(
                    async fn item_fn(ctx: &dyn Ctx) -> Result<Success, Failure> {
                        x
                    }
                ),
                "not async",
            ),
            (
                quote!(
                    fn item_fn<T>(ctx: &dyn Ctx) -> Result<Success, Failure> {
                        x
                    }
                ),
                "no generic",
            ),
            (
                quote!(
                    fn f(ctx: &dyn Ctx) {}
                ),
                "returns Result",
            ),
            (
                quote!(
                    fn f() -> Result<Success, Failure> {
                        x
                    }
                ),
                "a command takes",
            ),
            (
                quote!(
                    struct S;
                ),
                "goes on a function",
            ),
        ] {
            let out = expanded(quote!(name = "a", reads, help = "x"), item);
            assert!(
                out.contains("compile_error") && out.contains(want),
                "{want}: {out}"
            );
        }
    }
}
