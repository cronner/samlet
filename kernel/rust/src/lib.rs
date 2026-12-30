//! JS bindings for `index.js`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

use napi_derive::napi;

pub mod js;
pub mod port;
pub mod wire;

#[allow(unused_imports)]
use serde_json::Value;

/// mimalloc: faster than the system allocator per call, and batches on all cores do not
/// serialize on it.
#[cfg(feature = "global-allocator")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod utf16;

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

#[allow(dead_code)]
fn run<T>(f: impl FnOnce() -> Result<T, String>) -> napi::Result<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(result) => result.map_err(napi::Error::from_reason),
        Err(payload) => Err(napi::Error::from_reason(format!(
            "Rust panic: {}",
            panic_message(&*payload)
        ))),
    }
}

/// `fanNoegle`.
#[napi(js_name = "fanNoegle")]
pub fn fan_noegle(tekst: String) -> napi::Result<String> {
    crate::run(move || {
        let tekst = crate::js::from_json(&tekst)?;
        let out = port::fan_noegle(tekst)?;
        crate::js::to_json(&out)
    })
}

/// `faneTitel`.
#[napi(js_name = "faneTitel")]
pub fn fane_titel(fane: String) -> napi::Result<String> {
    crate::run(move || {
        let fane = crate::js::from_json(&fane)?;
        let out = port::fane_titel(fane)?;
        crate::js::to_json(&out)
    })
}

/// `vinduestitel`.
#[napi(js_name = "vinduestitel")]
pub fn vinduestitel(fane: String) -> napi::Result<String> {
    crate::run(move || {
        let fane = crate::js::from_json(&fane)?;
        let out = port::vinduestitel(fane)?;
        crate::js::to_json(&out)
    })
}

/// `linkFane`.
#[napi(js_name = "linkFane")]
pub fn link_fane(link: String) -> napi::Result<String> {
    crate::run(move || {
        let link = crate::js::from_json(&link)?;
        let out = port::link_fane(link)?;
        crate::js::to_json(&out)
    })
}

/// `linkTilGmail`.
#[napi(js_name = "linkTilGmail")]
pub fn link_til_gmail(link: String) -> napi::Result<String> {
    crate::run(move || {
        let link = crate::js::from_json(&link)?;
        let out = port::link_til_gmail(link)?;
        crate::js::to_json(&out)
    })
}

/// `parseArgs`.
#[napi(js_name = "parseArgs")]
pub fn parse_args(args: String, env_fane: String) -> napi::Result<String> {
    crate::run(move || {
        let args = crate::js::from_json(&args)?;
        let env_fane = crate::js::from_json(&env_fane)?;
        let out = port::parse_args(args, env_fane)?;
        crate::js::to_json(&out)
    })
}

/// `antalFaner`.
#[napi(js_name = "antalFaner")]
pub fn antal_faner() -> napi::Result<String> {
    crate::run(move || {
        let out = port::antal_faner()?;
        crate::js::to_json(&out)
    })
}

/// `faneNummer`.
#[napi(js_name = "faneNummer")]
pub fn fane_nummer(fane: String) -> napi::Result<String> {
    crate::run(move || {
        let fane = crate::js::from_json(&fane)?;
        let out = port::fane_nummer(fane)?;
        crate::js::to_json(&out)
    })
}

// ---- the binary wire ------------------------------------------------------------------------

type WireBuffers = (
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint8Array,
    napi::bindgen_prelude::Uint32Array,
);

thread_local! {
    static WIRE: std::cell::RefCell<Option<WireBuffers>> = const { std::cell::RefCell::new(None) };
    static PENDING: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Registers the argument, result and argument-length buffers `index.cjs` uses.
#[napi(js_name = "rustAnythingWireInit")]
pub fn rust_anything_wire_init(
    input: napi::bindgen_prelude::Uint8Array,
    output: napi::bindgen_prelude::Uint8Array,
    mut len: napi::bindgen_prelude::Uint32Array,
) {
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        if let Some((_, _, old)) = w.as_mut() {
            // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
            let old = unsafe { old.as_mut() };
            if let Some(owner) = old.get_mut(1) {
                *owner = 0;
            }
        }
        // SAFETY: the call is synchronous; JS does not touch `wLen` until it returns.
        if let Some(owner) = unsafe { len.as_mut() }.get_mut(1) {
            *owner = 1;
        }
        *w = Some((input, output, len));
    });
}

/// Copies a result that did not fit into the (now larger) result buffer.
#[napi(js_name = "rustAnythingWireFlush")]
pub fn rust_anything_wire_flush() -> f64 {
    let bytes = PENDING.with(|p| std::mem::take(&mut *p.borrow_mut()));
    WIRE.with(|w| {
        let mut w = w.borrow_mut();
        let Some((_, output, _)) = w.as_mut() else {
            return -1.0;
        };
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        n as f64
    })
}

/// Reads the argument bytes (`wLen[0]` of them), runs `f`, and writes its result; a negative
/// return is the size of a result that did not fit, kept for `rustAnythingWireFlush`.
fn wire_io(
    f: impl FnOnce(&mut wire::Reader, &mut wire::Writer) -> Result<(), String>,
) -> napi::Result<f64> {
    WIRE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let Some((input, output, len)) = guard.as_mut() else {
            return Err(napi::Error::from_reason(
                "rust-anything: the wire buffers are not registered",
            ));
        };
        let len = (len.first().copied().unwrap_or(0) as usize).min(input.len());
        let mut w = wire::Writer(SCRATCH.with(|s| std::mem::take(&mut *s.borrow_mut())));
        w.0.clear();
        let result = run(|| f(&mut wire::Reader::new(&input[..len]), &mut w));
        let keep = |w: wire::Writer| SCRATCH.with(|s| *s.borrow_mut() = w.0);
        match result {
            // A result of another shape than the TS type: JS runs the call through JSON.
            Err(e) if e.reason.starts_with(wire::MISMATCH) => {
                keep(w);
                return Ok(f64::NAN);
            }
            Err(e) => {
                keep(w);
                let mut m = wire::Writer::default();
                m.string16(&e.reason);
                // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
                let out = unsafe { output.as_mut() };
                if m.0.len() > out.len() {
                    return Err(e);
                }
                out[..m.0.len()].copy_from_slice(&m.0);
                return Ok(f64::INFINITY);
            }
            Ok(()) => {}
        }
        // SAFETY: the call is synchronous; JS does not touch `output` until it returns.
        let out = unsafe { output.as_mut() };
        let n = w.0.len();
        if n > out.len() {
            PENDING.with(|p| *p.borrow_mut() = w.0);
            return Ok(-(n as f64));
        }
        out[..n].copy_from_slice(&w.0);
        keep(w);
        Ok(n as f64)
    })
}

static S_FAN_NOEGLE_0: wire::Schema = wire::Schema::Dyn;
static S_FAN_NOEGLE_OUT: wire::Schema = wire::Schema::Dyn;

/// `fanNoegle` over the binary wire.
#[napi(js_name = "fanNoegleWire")]
pub fn fan_noegle_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let tekst: serde_json::Value = wire::read_value(r, &S_FAN_NOEGLE_0)?;
        let out = &port::fan_noegle(tekst)?;
        wire::write_value(w, out, &S_FAN_NOEGLE_OUT)?;
        Ok(())
    })
}

static S_FANE_TITEL_0: wire::Schema = wire::Schema::Dyn;
static S_FANE_TITEL_OUT: wire::Schema = wire::Schema::Dyn;

/// `faneTitel` over the binary wire.
#[napi(js_name = "faneTitelWire")]
pub fn fane_titel_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let fane: serde_json::Value = wire::read_value(r, &S_FANE_TITEL_0)?;
        let out = &port::fane_titel(fane)?;
        wire::write_value(w, out, &S_FANE_TITEL_OUT)?;
        Ok(())
    })
}

static S_VINDUESTITEL_0: wire::Schema = wire::Schema::Dyn;
static S_VINDUESTITEL_OUT: wire::Schema = wire::Schema::Dyn;

/// `vinduestitel` over the binary wire.
#[napi(js_name = "vinduestitelWire")]
pub fn vinduestitel_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let fane: serde_json::Value = wire::read_value(r, &S_VINDUESTITEL_0)?;
        let out = &port::vinduestitel(fane)?;
        wire::write_value(w, out, &S_VINDUESTITEL_OUT)?;
        Ok(())
    })
}

static S_LINK_FANE_0: wire::Schema = wire::Schema::Dyn;
static S_LINK_FANE_OUT: wire::Schema = wire::Schema::Dyn;

/// `linkFane` over the binary wire.
#[napi(js_name = "linkFaneWire")]
pub fn link_fane_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let link: serde_json::Value = wire::read_value(r, &S_LINK_FANE_0)?;
        let out = &port::link_fane(link)?;
        wire::write_value(w, out, &S_LINK_FANE_OUT)?;
        Ok(())
    })
}

static S_LINK_TIL_GMAIL_0: wire::Schema = wire::Schema::Dyn;
static S_LINK_TIL_GMAIL_OUT: wire::Schema = wire::Schema::Dyn;

/// `linkTilGmail` over the binary wire.
#[napi(js_name = "linkTilGmailWire")]
pub fn link_til_gmail_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let link: serde_json::Value = wire::read_value(r, &S_LINK_TIL_GMAIL_0)?;
        let out = &port::link_til_gmail(link)?;
        wire::write_value(w, out, &S_LINK_TIL_GMAIL_OUT)?;
        Ok(())
    })
}

static S_PARSE_ARGS_0: wire::Schema = wire::Schema::Dyn;
static S_PARSE_ARGS_1: wire::Schema = wire::Schema::Dyn;
static S_PARSE_ARGS_OUT: wire::Schema = wire::Schema::Dyn;

/// `parseArgs` over the binary wire.
#[napi(js_name = "parseArgsWire")]
pub fn parse_args_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let args: serde_json::Value = wire::read_value(r, &S_PARSE_ARGS_0)?;
        let env_fane: serde_json::Value = wire::read_value(r, &S_PARSE_ARGS_1)?;
        let out = &port::parse_args(args, env_fane)?;
        wire::write_value(w, out, &S_PARSE_ARGS_OUT)?;
        Ok(())
    })
}

static S_ANTAL_FANER_OUT: wire::Schema = wire::Schema::Dyn;

/// `antalFaner` over the binary wire.
#[napi(js_name = "antalFanerWire")]
pub fn antal_faner_wire() -> napi::Result<f64> {
    wire_io(|_r, w| {
        let out = &port::antal_faner()?;
        wire::write_value(w, out, &S_ANTAL_FANER_OUT)?;
        Ok(())
    })
}

static S_FANE_NUMMER_0: wire::Schema = wire::Schema::Dyn;
static S_FANE_NUMMER_OUT: wire::Schema = wire::Schema::Dyn;

/// `faneNummer` over the binary wire.
#[napi(js_name = "faneNummerWire")]
pub fn fane_nummer_wire() -> napi::Result<f64> {
    wire_io(|r, w| {
        let fane: serde_json::Value = wire::read_value(r, &S_FANE_NUMMER_0)?;
        let out = &port::fane_nummer(fane)?;
        wire::write_value(w, out, &S_FANE_NUMMER_OUT)?;
        Ok(())
    })
}
