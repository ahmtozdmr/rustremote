//! Late-bound calls on the control's automation (`IDispatch`) interfaces.

use std::mem::ManuallyDrop;

use windows::core::{Result, BSTR, GUID, PCWSTR};
use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{
    IDispatch, DISPATCH_FLAGS, DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT,
    DISPPARAMS,
};
use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
use windows::Win32::System::Variant::{
    VariantClear, VARIANT, VT_BOOL, VT_BSTR, VT_DISPATCH, VT_I2, VT_I4, VT_INT, VT_UI4, VT_UINT,
};

/// `LOCALE_USER_DEFAULT`.
const LOCALE: u32 = 0x0400;

/// An owned `VARIANT`, cleared when dropped.
#[derive(Default)]
#[repr(transparent)]
pub(super) struct Var(VARIANT);

impl Var {
    pub fn i4(value: i32) -> Self {
        let mut var = VARIANT::default();
        // SAFETY: a zeroed VARIANT is VT_EMPTY; type and value are set together.
        unsafe {
            let inner = &mut *var.Anonymous.Anonymous;
            inner.vt = VT_I4;
            inner.Anonymous.lVal = value;
        }
        Self(var)
    }

    pub fn u4(value: u32) -> Self {
        let mut var = VARIANT::default();
        // SAFETY: as in `i4`.
        unsafe {
            let inner = &mut *var.Anonymous.Anonymous;
            inner.vt = VT_UI4;
            inner.Anonymous.ulVal = value;
        }
        Self(var)
    }

    pub fn bool(value: bool) -> Self {
        let mut var = VARIANT::default();
        // SAFETY: as in `i4`.
        unsafe {
            let inner = &mut *var.Anonymous.Anonymous;
            inner.vt = VT_BOOL;
            inner.Anonymous.boolVal = if value { VARIANT_TRUE } else { VARIANT_FALSE };
        }
        Self(var)
    }

    pub fn text(value: &str) -> Self {
        let mut var = VARIANT::default();
        // SAFETY: as in `i4`; the BSTR is owned by the VARIANT and freed by VariantClear.
        unsafe {
            let inner = &mut *var.Anonymous.Anonymous;
            inner.vt = VT_BSTR;
            inner.Anonymous.bstrVal = ManuallyDrop::new(BSTR::from(value));
        }
        Self(var)
    }

    /// The automation object in this value, if it holds one.
    pub fn object(&self) -> Option<IDispatch> {
        // SAFETY: the union member is read only for the type it is tagged with.
        unsafe {
            let inner = &*self.0.Anonymous.Anonymous;
            if inner.vt == VT_DISPATCH {
                (*inner.Anonymous.pdispVal).clone()
            } else {
                None
            }
        }
    }

    /// The text in this value, if it holds one.
    pub fn string(&self) -> Option<String> {
        // SAFETY: the union member is read only for the type it is tagged with.
        unsafe {
            let inner = &*self.0.Anonymous.Anonymous;
            (inner.vt == VT_BSTR).then(|| inner.Anonymous.bstrVal.to_string())
        }
    }

    /// The integer in this value, if it holds one.
    pub fn int(&self) -> Option<i32> {
        int_of(&self.0)
    }
}

impl Drop for Var {
    fn drop(&mut self) {
        // SAFETY: the VARIANT was built here or filled in by `Invoke`.
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

/// The integer in a borrowed `VARIANT` (event arguments).
pub(super) fn int_of(var: &VARIANT) -> Option<i32> {
    // SAFETY: the union member is read only for the type it is tagged with.
    unsafe {
        let inner = &*var.Anonymous.Anonymous;
        match inner.vt {
            vt if vt == VT_I4 || vt == VT_INT => Some(inner.Anonymous.lVal),
            vt if vt == VT_UI4 || vt == VT_UINT => Some(inner.Anonymous.ulVal as i32),
            vt if vt == VT_I2 => Some(i32::from(inner.Anonymous.iVal)),
            vt if vt == VT_BOOL => Some(i32::from(inner.Anonymous.boolVal.0 != 0)),
            _ => None,
        }
    }
}

fn dispid(object: &IDispatch, name: &str) -> Result<i32> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let names = [PCWSTR(wide.as_ptr())];
    let mut id = 0;
    // SAFETY: one NUL-terminated name and room for one id, both alive for the call.
    unsafe { object.GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, LOCALE, &mut id)? };
    Ok(id)
}

fn invoke(object: &IDispatch, name: &str, flags: DISPATCH_FLAGS, args: &mut [Var]) -> Result<Var> {
    let id = dispid(object, name)?;
    // Arguments are passed last first.
    args.reverse();
    let mut named = DISPID_PROPERTYPUT;
    let put = flags == DISPATCH_PROPERTYPUT;
    let params = DISPPARAMS {
        // `Var` is `repr(transparent)` over VARIANT.
        rgvarg: args.as_mut_ptr().cast::<VARIANT>(),
        rgdispidNamedArgs: if put {
            &mut named
        } else {
            std::ptr::null_mut()
        },
        cArgs: args.len() as u32,
        cNamedArgs: u32::from(put),
    };
    let mut result = Var::default();
    // SAFETY: `params` points at `args.len()` live VARIANTs and `result` is a valid out value.
    unsafe {
        object.Invoke(
            id,
            &GUID::zeroed(),
            LOCALE,
            flags,
            &params,
            Some(&mut result.0),
            None,
            None,
        )?;
    }
    Ok(result)
}

/// Read a property.
pub(super) fn get(object: &IDispatch, name: &str) -> Result<Var> {
    invoke(object, name, DISPATCH_PROPERTYGET, &mut [])
}

/// Set a property.
pub(super) fn put(object: &IDispatch, name: &str, value: Var) -> Result<()> {
    invoke(object, name, DISPATCH_PROPERTYPUT, &mut [value]).map(drop)
}

/// Call a method.
pub(super) fn call<const N: usize>(object: &IDispatch, name: &str, args: [Var; N]) -> Result<()> {
    ask(object, name, args).map(drop)
}

/// Call a method that returns something.
pub(super) fn ask<const N: usize>(
    object: &IDispatch,
    name: &str,
    mut args: [Var; N],
) -> Result<Var> {
    invoke(object, name, DISPATCH_METHOD, &mut args)
}
