//! TextEncoder and TextDecoder: pure computation, so they run right here, synchronously,
//! instead of going through the loop like IO does.

use rquickjs::{Ctx, Exception, Function, Result, TypedArray};

const CLASSES: &str = include_str!("js/text.js");

pub fn install(ctx: &Ctx<'_>) -> Result<()> {
    let setup: Function = ctx.eval(CLASSES)?;

    setup.call((
        Function::new(ctx.clone(), encode)?,
        Function::new(ctx.clone(), decode)?,
    ))
}

fn encode<'js>(ctx: Ctx<'js>, text: String) -> Result<TypedArray<'js, u8>> {
    TypedArray::new(ctx, text.into_bytes())
}

fn decode<'js>(
    ctx: Ctx<'js>,
    bytes: TypedArray<'js, u8>,
    fatal: bool,
    ignore_bom: bool,
) -> Result<String> {
    // SAFETY: the bytes are turned into a String at once; no JS runs while the slice lives.
    let slice = unsafe { bytes.as_bytes() }.unwrap_or_default();
    let slice = match ignore_bom {
        true => slice,
        false => slice.strip_prefix(b"\xef\xbb\xbf").unwrap_or(slice),
    };

    if !fatal {
        return Ok(String::from_utf8_lossy(slice).into_owned());
    }

    match std::str::from_utf8(slice) {
        Ok(text) => Ok(text.to_string()),
        Err(_) => Err(Exception::throw_type(&ctx, "the data is not valid UTF-8")),
    }
}
