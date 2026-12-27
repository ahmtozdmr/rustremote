//! A minimal OLE in-place container for the RDP ActiveX control.
//!
//! No ATL: the container is a plain child window plus the site interfaces the
//! control asks for. Everything here must run on the thread that owns the
//! parent window (the UI thread, a single-threaded COM apartment), and a
//! [`MstscHost`] must never leave that thread.

// The COM methods declared here keep the names of their interface definitions.
#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use windows::core::{
    implement, interface, w, IUnknown, IUnknown_Vtbl, Interface, OutRef, Ref, Result as WinResult,
    BOOL, BSTR, GUID, HRESULT, PCWSTR,
};
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_CLASS_ALREADY_EXISTS, E_NOINTERFACE, E_NOTIMPL, HWND, LPARAM,
    LRESULT, RECT, SIZE, VARIANT_TRUE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateSolidBrush, DeleteObject, RedrawWindow, SetWindowRgn,
    RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RDW_UPDATENOW, RGN_DIFF,
};
use windows::Win32::System::Com::{
    CoCreateInstance, IAdviseSink, IAdviseSink_Impl, IConnectionPoint, IConnectionPointContainer,
    IDispatch, IDispatch_Impl, IDispatch_Vtbl, IMoniker, ITypeInfo, CLSCTX_INPROC_SERVER,
    DISPATCH_FLAGS, DISPPARAMS, DVASPECT_CONTENT, EXCEPINFO, FORMATETC, STGMEDIUM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    IOleClientSite, IOleClientSite_Impl, IOleContainer, IOleInPlaceActiveObject, IOleInPlaceFrame,
    IOleInPlaceFrame_Impl, IOleInPlaceObject, IOleInPlaceSite, IOleInPlaceSite_Impl,
    IOleInPlaceUIWindow, IOleInPlaceUIWindow_Impl, IOleObject, IOleWindow_Impl, OleInitialize,
    OleSetContainedObject, OLECLOSE_NOSAVE, OLEGETMONIKER, OLEINPLACEFRAMEINFO,
    OLEIVERB_INPLACEACTIVATE, OLEMENUGROUPWIDTHS, OLEWHICHMK,
};
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_BYREF};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindow, GetWindowRect,
    IsChild, IsWindowVisible, RegisterClassW, SetWindowPos, ShowWindow, GW_CHILD, HMENU, HWND_TOP,
    MSG, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNA,
    WINDOW_EX_STYLE, WM_SETFOCUS, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetAncestor, GetClassNameW, GetParent, GetWindowLongPtrW, SetWindowLongPtrW,
    GA_ROOT, GWL_STYLE, GW_HWNDNEXT, SWP_FRAMECHANGED,
};

use super::dispatch::{ask, call, get, int_of, put, Var};
use super::{event_from_dispatch, event_id, MstscConfig, MstscEvent, PixelRect, CONTROL_CLASSES};
use crate::error::{ProtoRdpError, Result};

/// `IMsTscAxEvents`, the control's outgoing dispatch interface.
const EVENTS_IID: GUID = IMsTscAxEvents::IID;
/// `INPLACE_E_NOTOOLSPACE`: the container offers no room for toolbars.
const NO_TOOL_SPACE: HRESULT = HRESULT(0x800401A1_u32 as i32);
/// Newest first; a control only knows the ones up to its own version.
const ADVANCED_SETTINGS: [&str; 8] = [
    "AdvancedSettings9",
    "AdvancedSettings8",
    "AdvancedSettings7",
    "AdvancedSettings6",
    "AdvancedSettings5",
    "AdvancedSettings4",
    "AdvancedSettings3",
    "AdvancedSettings2",
];

/// The part of the control's password interface used here: its first method.
#[interface("C1E6743A-41C1-4A74-832A-0DD06C1C7A0E")]
unsafe trait IMsTscNonScriptable: IUnknown {
    unsafe fn put_ClearTextPassword(&self, password: *const u16) -> HRESULT;
}

/// `IMsRdpClientNonScriptable3` up to `PromptForCredentials`. The slots before
/// it belong to the three base interfaces (10 + 2 + 2 methods, the last two are
/// `UIParentWindowHandle`) and to `ShowRedirectionWarningDialog` (put, get);
/// the numbered ones are never called.
#[interface("B3378D90-0728-45C7-8ED7-B6159FB92219")]
unsafe trait IMsRdpClientNonScriptable3: IUnknown {
    unsafe fn slot00(&self) -> HRESULT;
    unsafe fn slot01(&self) -> HRESULT;
    unsafe fn slot02(&self) -> HRESULT;
    unsafe fn slot03(&self) -> HRESULT;
    unsafe fn slot04(&self) -> HRESULT;
    unsafe fn slot05(&self) -> HRESULT;
    unsafe fn slot06(&self) -> HRESULT;
    unsafe fn slot07(&self) -> HRESULT;
    unsafe fn slot08(&self) -> HRESULT;
    unsafe fn slot09(&self) -> HRESULT;
    unsafe fn slot10(&self) -> HRESULT;
    unsafe fn slot11(&self) -> HRESULT;
    unsafe fn put_UIParentWindowHandle(&self, window: HWND) -> HRESULT;
    unsafe fn slot13(&self) -> HRESULT;
    unsafe fn slot14(&self) -> HRESULT;
    unsafe fn slot15(&self) -> HRESULT;
    unsafe fn put_PromptForCredentials(&self, prompt: i16) -> HRESULT;
    unsafe fn get_PromptForCredentials(&self, prompt: *mut i16) -> HRESULT;
}

fn failed(what: &str, err: &windows::core::Error) -> ProtoRdpError {
    ProtoRdpError::NativeControl(format!(
        "{what}: {} (0x{:08X})",
        err.message(),
        err.code().0 as u32
    ))
}

fn com<T>(what: &str, result: WinResult<T>) -> Result<T> {
    result.map_err(|err| failed(what, &err))
}

/// Set a property the session can live without.
fn optional(object: &IDispatch, name: &str, value: Var) {
    if let Err(err) = put(object, name, value) {
        tracing::debug!("mstscax: {name} was not set: {err}");
    }
}

fn client_area(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out value; a failure leaves it empty.
    let _ = unsafe { GetClientRect(hwnd, &mut rect) };
    rect
}

/// The site the control lives in.
#[implement(IOleClientSite, IOleInPlaceSite, IAdviseSink)]
struct Site {
    hwnd: HWND,
    frame: IOleInPlaceFrame,
}

impl IOleClientSite_Impl for Site_Impl {
    fn SaveObject(&self) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn GetMoniker(&self, _assign: &OLEGETMONIKER, _which: &OLEWHICHMK) -> WinResult<IMoniker> {
        Err(E_NOTIMPL.into())
    }

    fn GetContainer(&self) -> WinResult<IOleContainer> {
        Err(E_NOINTERFACE.into())
    }

    fn ShowObject(&self) -> WinResult<()> {
        Ok(())
    }

    fn OnShowWindow(&self, _show: BOOL) -> WinResult<()> {
        Ok(())
    }

    fn RequestNewObjectLayout(&self) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IOleWindow_Impl for Site_Impl {
    fn GetWindow(&self) -> WinResult<HWND> {
        Ok(self.hwnd)
    }

    fn ContextSensitiveHelp(&self, _enter: BOOL) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IOleInPlaceSite_Impl for Site_Impl {
    fn CanInPlaceActivate(&self) -> WinResult<()> {
        Ok(())
    }

    fn OnInPlaceActivate(&self) -> WinResult<()> {
        Ok(())
    }

    fn OnUIActivate(&self) -> WinResult<()> {
        Ok(())
    }

    fn GetWindowContext(
        &self,
        frame: OutRef<IOleInPlaceFrame>,
        document: OutRef<IOleInPlaceUIWindow>,
        position: *mut RECT,
        clip: *mut RECT,
        info: *mut OLEINPLACEFRAMEINFO,
    ) -> WinResult<()> {
        frame.write(Some(self.frame.clone()))?;
        let _ = document.write(None);
        let area = client_area(self.hwnd);
        // SAFETY: the control passes valid out pointers; null ones are skipped.
        unsafe {
            if let Some(position) = position.as_mut() {
                *position = area;
            }
            if let Some(clip) = clip.as_mut() {
                *clip = area;
            }
            if let Some(info) = info.as_mut() {
                info.fMDIApp = false.into();
                info.hwndFrame = self.hwnd;
                info.haccel = Default::default();
                info.cAccelEntries = 0;
            }
        }
        Ok(())
    }

    fn Scroll(&self, _extent: &SIZE) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn OnUIDeactivate(&self, _undoable: BOOL) -> WinResult<()> {
        Ok(())
    }

    fn OnInPlaceDeactivate(&self) -> WinResult<()> {
        Ok(())
    }

    fn DiscardUndoState(&self) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn DeactivateAndUndo(&self) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn OnPosRectChange(&self, _position: *const RECT) -> WinResult<()> {
        Ok(())
    }
}

impl IAdviseSink_Impl for Site_Impl {
    fn OnDataChange(&self, _format: *const FORMATETC, _medium: *const STGMEDIUM) {}

    fn OnViewChange(&self, _aspect: u32, _index: i32) {}

    fn OnRename(&self, _moniker: Ref<IMoniker>) {}

    fn OnSave(&self) {}

    fn OnClose(&self) {}
}

/// The frame the control would merge menus and toolbars into; it has none.
#[implement(IOleInPlaceFrame)]
struct Frame {
    hwnd: HWND,
}

impl IOleWindow_Impl for Frame_Impl {
    fn GetWindow(&self) -> WinResult<HWND> {
        Ok(self.hwnd)
    }

    fn ContextSensitiveHelp(&self, _enter: BOOL) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IOleInPlaceUIWindow_Impl for Frame_Impl {
    fn GetBorder(&self) -> WinResult<RECT> {
        Err(NO_TOOL_SPACE.into())
    }

    fn RequestBorderSpace(&self, _widths: *const RECT) -> WinResult<()> {
        Err(NO_TOOL_SPACE.into())
    }

    fn SetBorderSpace(&self, _widths: *const RECT) -> WinResult<()> {
        Ok(())
    }

    fn SetActiveObject(
        &self,
        _object: Ref<IOleInPlaceActiveObject>,
        _name: &PCWSTR,
    ) -> WinResult<()> {
        Ok(())
    }
}

impl IOleInPlaceFrame_Impl for Frame_Impl {
    fn InsertMenus(&self, _menu: HMENU, _widths: *mut OLEMENUGROUPWIDTHS) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetMenu(&self, _menu: HMENU, _ole_menu: isize, _active: HWND) -> WinResult<()> {
        Ok(())
    }

    fn RemoveMenus(&self, _menu: HMENU) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn SetStatusText(&self, _text: &PCWSTR) -> WinResult<()> {
        Ok(())
    }

    fn EnableModeless(&self, _enable: BOOL) -> WinResult<()> {
        Ok(())
    }

    fn TranslateAccelerator(&self, _message: *const MSG, _id: u16) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }
}

/// The control's outgoing interface. It has no methods of its own (events
/// arrive through `IDispatch::Invoke`), but the control asks the sink for
/// exactly this interface and refuses the subscription
/// (`CONNECT_E_CANNOTCONNECT`) when the sink only answers to `IDispatch`.
#[interface("336D5562-EFA8-482E-8CB3-C5C0FC7A7DB6")]
unsafe trait IMsTscAxEvents: IDispatch {}

impl IMsTscAxEvents_Impl for EventSink_Impl {}

/// Receives the control's events.
#[implement(IMsTscAxEvents)]
struct EventSink {
    /// Released with the subscription in `close`.
    control: IDispatch,
    handler: Box<dyn Fn(MstscEvent)>,
}

impl EventSink {
    /// Windows' own words for the end of a session, in the language of Windows.
    fn describe_end(&self, reason: i32, extended: i32) -> Option<String> {
        let args = [Var::u4(reason as u32), Var::u4(extended as u32)];
        let text = ask(&self.control, "GetErrorDescription", args)
            .inspect_err(|err| tracing::debug!("mstscax: no description of the end: {err}"))
            .ok()?
            .string()?;
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }
}

impl IDispatch_Impl for EventSink_Impl {
    fn GetTypeInfoCount(&self) -> WinResult<u32> {
        Ok(0)
    }

    fn GetTypeInfo(&self, _index: u32, _locale: u32) -> WinResult<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }

    fn GetIDsOfNames(
        &self,
        _iid: *const GUID,
        _names: *const PCWSTR,
        _count: u32,
        _locale: u32,
        _ids: *mut i32,
    ) -> WinResult<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(
        &self,
        id: i32,
        _iid: *const GUID,
        _locale: u32,
        _flags: DISPATCH_FLAGS,
        params: *const DISPPARAMS,
        result: *mut VARIANT,
        _exception: *mut EXCEPINFO,
        _arg_error: *mut u32,
    ) -> WinResult<()> {
        // SAFETY: the control passes a DISPPARAMS with `cArgs` readable VARIANTs.
        let args: &[VARIANT] = unsafe {
            match params.as_ref() {
                Some(p) if !p.rgvarg.is_null() && p.cArgs > 0 => {
                    std::slice::from_raw_parts(p.rgvarg, p.cArgs as usize)
                }
                _ => &[],
            }
        };
        if matches!(
            id,
            event_id::CONFIRM_CLOSE | event_id::RECEIVED_TS_PUBLIC_KEY
        ) {
            // SAFETY: by-reference arguments point at the caller's VARIANT_BOOL.
            unsafe { answer_yes(args, result) };
        }
        // Arguments arrive last first.
        let numbers: Vec<i32> = args
            .iter()
            .rev()
            .map(|arg| int_of(arg).unwrap_or_default())
            .collect();
        let extended = if id == event_id::DISCONNECTED {
            get(&self.control, "ExtendedDisconnectReason")
                .ok()
                .and_then(|value| value.int())
                .unwrap_or_default()
        } else {
            0
        };
        if extended != 0 {
            tracing::info!("mstscax: extended disconnect reason {extended}");
        }
        let text = (id == event_id::DISCONNECTED)
            .then(|| self.describe_end(numbers.first().copied().unwrap_or_default(), extended))
            .flatten();
        if let Some(event) = event_from_dispatch(id, &numbers, extended, text) {
            // A panic must not cross into the control.
            if catch_unwind(AssertUnwindSafe(|| (self.handler)(event))).is_err() {
                tracing::error!("mstscax: the event handler panicked");
            }
        }
        Ok(())
    }
}

/// Answer the events that ask "may I go on?" with yes.
unsafe fn answer_yes(args: &[VARIANT], result: *mut VARIANT) {
    let by_ref_bool = VT_BOOL.0 | VT_BYREF.0;
    for arg in args {
        // SAFETY: the union member is read only for the type it is tagged with.
        unsafe {
            let inner = &arg.Anonymous.Anonymous;
            if inner.vt.0 == by_ref_bool {
                if let Some(answer) = inner.Anonymous.pboolVal.as_mut() {
                    *answer = VARIANT_TRUE;
                }
            }
        }
    }
    // SAFETY: a non-null result is an empty VARIANT owned by the caller.
    unsafe {
        if let Some(result) = result.as_mut() {
            let inner = &mut *result.Anonymous.Anonymous;
            inner.vt = VT_BOOL;
            inner.Anonymous.boolVal = VARIANT_TRUE;
        }
    }
}

unsafe extern "system" fn container_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: plain window calls on the window this procedure was called for.
    unsafe {
        if message == WM_SETFOCUS {
            // The keyboard belongs to the control inside.
            if let Ok(child) = GetWindow(hwnd, GW_CHILD) {
                let _ = SetFocus(Some(child));
                return LRESULT(0);
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

const CLASS_NAME: PCWSTR = w!("RustRemoteMstscHost");

fn register_class() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        // SAFETY: the class structure only refers to static data.
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(container_proc),
                hInstance: GetModuleHandleW(None).map(Into::into).unwrap_or_default(),
                lpszClassName: CLASS_NAME,
                // Dark slate, not the page's black: it tells apart "this window
                // is in front but the control draws nothing" from "the page is
                // drawn over this window". The brush lives as long as the class.
                hbrBackground: CreateSolidBrush(COLORREF(0x003B_291E)),
                ..Default::default()
            };
            RegisterClassW(&class) != 0 || GetLastError() == ERROR_CLASS_ALREADY_EXISTS
        }
    })
}

/// One hosted RDP control with its container window.
///
/// Give a child window the shape of its rectangle without `cut` (seen from its
/// top left corner); without any the whole rectangle is back. `false` when the
/// window did not take the shape. Call it on the thread that owns the window.
pub fn shape_window(hwnd: HWND, bounds: &PixelRect, cut: &[PixelRect]) -> bool {
    // SAFETY: window and region calls on the owning thread. Every region is
    // freed here, except the one the window takes over.
    unsafe {
        let region = (!cut.is_empty()).then(|| {
            let region = CreateRectRgn(0, 0, bounds.width, bounds.height);
            for hole in cut {
                let part = CreateRectRgn(hole.x, hole.y, hole.x + hole.width, hole.y + hole.height);
                let _ = CombineRgn(Some(region), Some(region), Some(part), RGN_DIFF);
                let _ = DeleteObject(part.into());
            }
            region
        });
        let taken = SetWindowRgn(hwnd, region, true) != 0;
        if let (false, Some(region)) = (taken, region) {
            let _ = DeleteObject(region.into());
        }
        // The window paints the parts that are free again.
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
        taken
    }
}

/// Dropping a host without [`MstscHost::close`] leaks the control; it is not
/// torn down implicitly because that must happen at a chosen moment on the UI
/// thread.
pub struct MstscHost {
    hwnd: HWND,
    ole: IOleObject,
    control: IDispatch,
    in_place: Option<IOleInPlaceObject>,
    /// The control's own window inside the container.
    view: Option<HWND>,
    events: Option<(IConnectionPoint, u32)>,
    advise: Option<u32>,
    class: &'static str,
    follows_size: bool,
    /// Where the container is, in the parent's coordinates.
    bounds: Cell<PixelRect>,
    /// Areas of the parent left free for the page, see [`MstscHost::set_holes`].
    holes: RefCell<Vec<PixelRect>>,
}

impl MstscHost {
    /// Create the control inside `parent` (a window handle of the calling
    /// thread), configure it and start connecting.
    ///
    /// `on_event` is called on this thread, from inside the control. It must
    /// return quickly and must not call back into the host.
    pub fn open(
        parent: isize,
        rect: PixelRect,
        visible: bool,
        config: &MstscConfig,
        on_event: Box<dyn Fn(MstscEvent)>,
    ) -> Result<Self> {
        if !register_class() {
            return Err(ProtoRdpError::NativeControl(
                "the container window class could not be registered".into(),
            ));
        }
        // SAFETY: called on the thread that owns `parent`; all pointers are valid for the call.
        let hwnd = com("container window", unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS_NAME,
                PCWSTR::null(),
                WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                Some(HWND(parent as *mut c_void)),
                None,
                GetModuleHandleW(None).ok().map(Into::into),
                None,
            )
        })?;
        let created = create_control().and_then(|(ole, class)| {
            let control = com("IDispatch", ole.cast::<IDispatch>())?;
            Ok((ole, control, class))
        });
        let (ole, control, class) = match created {
            Ok(parts) => parts,
            Err(err) => {
                // SAFETY: the window was created above and holds nothing yet.
                let _ = unsafe { DestroyWindow(hwnd) };
                return Err(err);
            }
        };
        let mut host = Self {
            hwnd,
            ole,
            control,
            in_place: None,
            view: None,
            events: None,
            advise: None,
            class,
            follows_size: config.fixed_size.is_none(),
            bounds: Cell::new(rect),
            holes: RefCell::default(),
        };
        match host.start(rect, config, on_event) {
            Ok(()) => {
                tracing::info!("mstscax: {class} is connecting");
                if visible {
                    host.set_visible(true);
                }
                Ok(host)
            }
            Err(err) => {
                host.close();
                Err(err)
            }
        }
    }

    fn start(
        &mut self,
        rect: PixelRect,
        config: &MstscConfig,
        on_event: Box<dyn Fn(MstscEvent)>,
    ) -> Result<()> {
        let frame: IOleInPlaceFrame = Frame { hwnd: self.hwnd }.into();
        let site: IOleClientSite = Site {
            hwnd: self.hwnd,
            frame,
        }
        .into();
        let area = RECT {
            left: 0,
            top: 0,
            right: rect.width,
            bottom: rect.height,
        };
        // SAFETY: COM calls on this thread's apartment with live interface pointers.
        unsafe {
            com("SetClientSite", self.ole.SetClientSite(&site))?;
            let _ = OleSetContainedObject(&self.ole, true);
            if let Ok(sink) = site.cast::<IAdviseSink>() {
                self.advise = self.ole.Advise(&sink).ok();
            }
            let _ = self.ole.SetHostNames(w!("RustRemote"), PCWSTR::null());
            com(
                "in-place activation",
                self.ole.DoVerb(
                    OLEIVERB_INPLACEACTIVATE.0,
                    std::ptr::null(),
                    &site,
                    0,
                    self.hwnd,
                    &area,
                ),
            )?;
            self.in_place = self.ole.cast::<IOleInPlaceObject>().ok();
            self.view = self
                .in_place
                .as_ref()
                .and_then(|in_place| in_place.GetWindow().ok())
                .filter(|view| !view.is_invalid());
        }
        self.fit_control(rect.width, rect.height);
        tracing::info!("mstscax: activated, {}", self.describe());
        // SAFETY: as above.
        unsafe {
            let sink: IUnknown = EventSink {
                control: self.control.clone(),
                handler: on_event,
            }
            .into();
            let container = com(
                "IConnectionPointContainer",
                self.control.cast::<IConnectionPointContainer>(),
            )?;
            let point = com("event source", container.FindConnectionPoint(&EVENTS_IID))?;
            let cookie = com("event subscription", point.Advise(&sink))?;
            self.events = Some((point, cookie));
        }
        self.configure(rect, config)?;
        com("Connect", call(&self.control, "Connect", []))
    }

    fn configure(&self, rect: PixelRect, config: &MstscConfig) -> Result<()> {
        let control = &self.control;
        com("Server", put(control, "Server", Var::text(&config.server)))?;
        if !config.username.is_empty() {
            com(
                "UserName",
                put(control, "UserName", Var::text(&config.username)),
            )?;
        }
        if let Some(domain) = config.domain.as_deref().filter(|d| !d.is_empty()) {
            com("Domain", put(control, "Domain", Var::text(domain)))?;
        }
        let (width, height) = config.fixed_size.unwrap_or_else(|| rect.desktop_size());
        optional(control, "DesktopWidth", Var::i4(width as i32));
        optional(control, "DesktopHeight", Var::i4(height as i32));

        let advanced = ADVANCED_SETTINGS
            .iter()
            .find_map(|name| get(control, name).ok()?.object())
            .ok_or_else(|| ProtoRdpError::NativeControl("no AdvancedSettings object".into()))?;
        com(
            "RDPPort",
            put(&advanced, "RDPPort", Var::i4(i32::from(config.port))),
        )?;
        optional(&advanced, "EnableCredSspSupport", Var::bool(config.nla));
        if config.check_certificate {
            // 2: when Windows cannot verify the server (self-signed certificates
            // of internal and older servers) it shows the certificate and asks.
            // "Don't ask me again" remembers it until it changes. Without this
            // setting the control would connect unchecked, so it has to succeed.
            com(
                "AuthenticationLevel",
                put(&advanced, "AuthenticationLevel", Var::u4(2)),
            )?;
            self.own_dialogs();
        } else {
            // 0: connect even when the certificate cannot be verified.
            optional(&advanced, "AuthenticationLevel", Var::u4(0));
        }
        optional(&advanced, "SmartSizing", Var::bool(true));
        if config.clipboard {
            optional(&advanced, "RedirectClipboard", Var::bool(true));
        } else {
            // The control shares it by default, so turning it off has to succeed.
            com(
                "RedirectClipboard",
                put(&advanced, "RedirectClipboard", Var::bool(false)),
            )?;
        }
        optional(&advanced, "EnableAutoReconnect", Var::bool(true));
        optional(&advanced, "DisplayConnectionBar", Var::bool(false));
        // A tab connecting in the background must not take the keyboard.
        optional(&advanced, "GrabFocusOnConnect", Var::bool(false));

        self.set_password(&config.password)?;
        self.disable_credential_prompt();
        Ok(())
    }

    /// Hand the password to the control, in memory only.
    fn set_password(&self, password: &str) -> Result<()> {
        if password.is_empty() {
            return Ok(());
        }
        let secrets = com(
            "IMsTscNonScriptable",
            self.control.cast::<IMsTscNonScriptable>(),
        )?;
        let text = BSTR::from(password);
        let length = text.len();
        let raw = text.into_raw();
        // SAFETY: `raw` is a BSTR of `length` characters owned here. The control
        // copies it; our copy is wiped before it is freed.
        let result = unsafe {
            let result = secrets.put_ClearTextPassword(raw).ok();
            std::ptr::write_bytes(raw.cast_mut(), 0, length);
            drop(BSTR::from_raw(raw));
            result
        };
        com("password", result)
    }

    /// Dialogs of the control belong to the app's window. By default they belong
    /// to the control's, which is hidden until the session is up.
    fn own_dialogs(&self) {
        let owner = self
            .control
            .cast::<IMsRdpClientNonScriptable3>()
            // SAFETY: the parent is a live window of this thread.
            .and_then(|settings| unsafe {
                let main = GetAncestor(self.hwnd, GA_ROOT);
                settings.put_UIParentWindowHandle(main).ok()
            });
        if let Err(err) = owner {
            tracing::warn!("mstscax: dialogs have no owner: {err}");
        }
    }

    /// The control must fail with a reason instead of opening its own
    /// credential dialog over the app.
    fn disable_credential_prompt(&self) {
        let Ok(settings) = self.control.cast::<IMsRdpClientNonScriptable3>() else {
            return;
        };
        let mut prompt = 0_i16;
        // SAFETY: `prompt` is a valid VARIANT_BOOL out value.
        unsafe {
            if settings.get_PromptForCredentials(&mut prompt).is_ok() && prompt != 0 {
                let result = settings.put_PromptForCredentials(0);
                tracing::debug!("mstscax: PromptForCredentials turned off: {result:?}");
            }
        }
    }

    /// Name of the control class in use.
    pub fn control_class(&self) -> &'static str {
        self.class
    }

    /// Move and resize the container; the picture is scaled to it.
    pub fn set_bounds(&self, rect: PixelRect) {
        // SAFETY: window and COM calls on the owning thread.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        self.bounds.set(rect);
        if !self.holes.borrow().is_empty() {
            self.apply_holes();
        }
        self.fit_control(rect.width, rect.height);
    }

    /// Leave these areas (in the parent's coordinates) to the page, so that a
    /// menu shows over the picture while the rest of it stays visible. Empty
    /// gives the whole area back to the picture.
    pub fn set_holes(&self, holes: Vec<PixelRect>) {
        if *self.holes.borrow() == holes {
            return;
        }
        self.holes.replace(holes);
        self.apply_holes();
    }

    /// Shape the container's window: its rectangle without the holes. The page
    /// is drawn there because its window clips only what this one covers.
    fn apply_holes(&self) {
        let bounds = self.bounds.get();
        let cut: Vec<PixelRect> = self
            .holes
            .borrow()
            .iter()
            .filter_map(|hole| bounds.cut_out(hole))
            .collect();
        if !shape_window(self.hwnd, &bounds, &cut) {
            tracing::warn!("mstscax: the window did not take its new shape");
        }
    }

    /// Make the control fill the container and make sure its window shows.
    ///
    /// In-place activation alone does not do that reliably: the control can
    /// keep a window of its default size, or one that was never shown, and
    /// the container then stays black although the session is up.
    fn fit_control(&self, width: i32, height: i32) {
        let area = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // SAFETY: window and COM calls on the owning thread with live objects.
        unsafe {
            // The control's size in 0.01 mm, as OLE containers announce it.
            let dpi = match GetDpiForWindow(self.hwnd) {
                0 => 96,
                dpi => dpi as i32,
            };
            let extent = SIZE {
                cx: width.saturating_mul(2540) / dpi,
                cy: height.saturating_mul(2540) / dpi,
            };
            let _ = self.ole.SetExtent(DVASPECT_CONTENT, &extent);
            if let Some(in_place) = &self.in_place {
                let _ = in_place.SetObjectRects(&area, &area);
            }
            if let Some(view) = self.view {
                let _ = SetWindowPos(
                    view,
                    None,
                    0,
                    0,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    /// Keep the app's web content from being drawn over this window.
    ///
    /// The page is composed by the system from the webview's own child
    /// window. Unless that window clips its siblings, the page is put on the
    /// screen over the whole of its area, including the part this window
    /// covers, and the remote desktop (plain window painting) never shows
    /// although it is in front. With the style set, the page leaves the
    /// covered part alone; it gets it back as soon as this window is hidden.
    fn clip_siblings(&self) {
        // SAFETY: style changes on windows of this thread's own main window.
        unsafe {
            let Ok(parent) = GetParent(self.hwnd) else {
                return;
            };
            let mut next = GetWindow(parent, GW_CHILD).ok();
            while let Some(sibling) = next {
                next = GetWindow(sibling, GW_HWNDNEXT).ok();
                if sibling == self.hwnd {
                    continue;
                }
                let style = GetWindowLongPtrW(sibling, GWL_STYLE);
                let clip = WS_CLIPSIBLINGS.0 as isize;
                if style & clip == 0 {
                    SetWindowLongPtrW(sibling, GWL_STYLE, style | clip);
                    let _ = SetWindowPos(
                        sibling,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                    tracing::info!("mstscax: a sibling window now clips its siblings");
                }
            }
        }
    }

    /// The main window's child windows from front to back and the windows
    /// inside the control, for the log.
    pub fn describe_windows(&self) -> String {
        fn line(hwnd: HWND) -> String {
            let mut name = [0_u16; 64];
            let mut rect = RECT::default();
            // SAFETY: plain queries on windows of this thread.
            let (len, visible, style) = unsafe {
                let _ = GetWindowRect(hwnd, &mut rect);
                (
                    GetClassNameW(hwnd, &mut name).max(0) as usize,
                    IsWindowVisible(hwnd).as_bool(),
                    GetWindowLongPtrW(hwnd, GWL_STYLE),
                )
            };
            format!(
                "{} {}x{} {}{}",
                String::from_utf16_lossy(&name[..len.min(name.len())]),
                rect.right - rect.left,
                rect.bottom - rect.top,
                if visible { "visible" } else { "hidden" },
                if style & WS_CLIPSIBLINGS.0 as isize != 0 {
                    " clipsiblings"
                } else {
                    ""
                }
            )
        }
        unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
            // SAFETY: `list` is the `Vec` passed to `EnumChildWindows` below.
            let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
            list.push(hwnd);
            (list.len() < 24).into()
        }
        let mut siblings = Vec::new();
        let mut inner: Vec<HWND> = Vec::new();
        // SAFETY: window queries on this thread; `inner` outlives the enumeration.
        unsafe {
            let mut next = GetParent(self.hwnd)
                .ok()
                .and_then(|parent| GetWindow(parent, GW_CHILD).ok());
            while let Some(sibling) = next {
                let mark = if sibling == self.hwnd { "*" } else { "" };
                siblings.push(format!("{mark}{}", line(sibling)));
                next = GetWindow(sibling, GW_HWNDNEXT).ok();
                if siblings.len() >= 16 {
                    break;
                }
            }
            let _ = EnumChildWindows(
                Some(self.hwnd),
                Some(collect),
                LPARAM(&mut inner as *mut Vec<HWND> as isize),
            );
        }
        let inner: Vec<String> = inner.into_iter().map(line).collect();
        format!(
            "front to back [{}], inside [{}]",
            siblings.join("; "),
            inner.join("; ")
        )
    }

    /// Sizes and visibility of the windows involved, for the log.
    pub fn describe(&self) -> String {
        let window = |hwnd: HWND| {
            let mut rect = RECT::default();
            // SAFETY: plain queries on a window of this thread.
            let visible = unsafe {
                let _ = GetWindowRect(hwnd, &mut rect);
                IsWindowVisible(hwnd).as_bool()
            };
            format!(
                "{}x{} at {},{} {}",
                rect.right - rect.left,
                rect.bottom - rect.top,
                rect.left,
                rect.top,
                if visible { "visible" } else { "hidden" }
            )
        };
        let view = match self.view {
            Some(view) => window(view),
            None => "none".to_owned(),
        };
        let number = |name: &str| {
            get(&self.control, name)
                .ok()
                .and_then(|v| v.int())
                .map_or_else(|| "?".to_owned(), |n| n.to_string())
        };
        format!(
            "container {}, control window {view}, state {}, desktop {}x{}",
            window(self.hwnd),
            number("Connected"),
            number("DesktopWidth"),
            number("DesktopHeight"),
        )
    }

    /// Show the container above the web content, or hide it.
    pub fn set_visible(&self, visible: bool) {
        // SAFETY: window calls on the owning thread.
        unsafe {
            if visible {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                if let Some(view) = self.view {
                    let _ = ShowWindow(view, SW_SHOWNA);
                }
                self.clip_siblings();
                // Nothing was painted while the container was hidden.
                let _ = RedrawWindow(
                    Some(self.hwnd),
                    None,
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW,
                );
            } else {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// Ask the server to change the desktop to the container's size and
    /// return that size. `None` when that is not possible (fixed size, not
    /// logged on, a control older than version 9, a server before Windows
    /// 8.1); the picture is scaled then.
    pub fn fit_session(&self) -> Option<(u32, u32)> {
        if !self.follows_size {
            return None;
        }
        let area = client_area(self.hwnd);
        let (width, height) = PixelRect {
            x: 0,
            y: 0,
            width: area.right,
            height: area.bottom,
        }
        .desktop_size();
        let size = || [Var::u4(width), Var::u4(height)];
        let [w, h] = size();
        let [physical_w, physical_h] = size();
        call(
            &self.control,
            "UpdateSessionDisplaySettings",
            [
                w,
                h,
                physical_w,
                physical_h,
                Var::u4(0),
                Var::u4(100),
                Var::u4(100),
            ],
        )
        .ok()
        .map(|()| (width, height))
    }

    fn is_connected(&self) -> bool {
        get(&self.control, "Connected")
            .ok()
            .and_then(|v| v.int())
            .is_some_and(|state| state != 0)
    }

    /// Connect again after the session ended. Does nothing while one is up.
    pub fn reconnect(&self) -> Result<()> {
        if self.is_connected() {
            return Ok(());
        }
        com("Connect", call(&self.control, "Connect", []))
    }

    /// Give the keyboard to the remote session.
    pub fn focus(&self) {
        // SAFETY: window calls on the owning thread.
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    /// Whether the keyboard is in the remote session.
    pub fn has_focus(&self) -> bool {
        // SAFETY: window calls on the owning thread.
        unsafe {
            let focus = GetFocus();
            !focus.is_invalid() && (focus == self.hwnd || IsChild(self.hwnd, focus).as_bool())
        }
    }

    /// Disconnect, release the control and destroy the container window.
    pub fn close(mut self) {
        // SAFETY: COM and window calls on the owning thread, each on a live
        // object; failures are ignored because the goal is to let go of everything.
        unsafe {
            if let Some((point, cookie)) = self.events.take() {
                let _ = point.Unadvise(cookie);
            }
            if self.is_connected() {
                let _ = call(&self.control, "Disconnect", []);
            }
            if let Some(in_place) = self.in_place.take() {
                let _ = in_place.InPlaceDeactivate();
            }
            let _ = self.ole.Close(OLECLOSE_NOSAVE);
            if let Some(cookie) = self.advise.take() {
                let _ = self.ole.Unadvise(cookie);
            }
            let _ = self.ole.SetClientSite(None);
            let _ = DestroyWindow(self.hwnd);
        }
        tracing::info!("mstscax: {} closed", self.class);
    }
}

/// Create the newest control version the system has.
fn create_control() -> Result<(IOleObject, &'static str)> {
    // SAFETY: COM calls on this thread. OLE is normally initialised already
    // (drag and drop of the window); a second call only adds a reference.
    unsafe {
        if let Err(err) = OleInitialize(None) {
            return Err(failed("OleInitialize", &err));
        }
        let mut last = None;
        for class in CONTROL_CLASSES {
            let clsid = GUID::from_u128(class.clsid);
            match CoCreateInstance::<_, IOleObject>(&clsid, None, CLSCTX_INPROC_SERVER) {
                Ok(ole) => return Ok((ole, class.name)),
                Err(err) => {
                    tracing::debug!("mstscax: {} is not available: {err}", class.name);
                    last = Some(err);
                }
            }
        }
        Err(match last {
            Some(err) => failed("no RDP control is registered", &err),
            None => ProtoRdpError::NativeControl("no RDP control is registered".into()),
        })
    }
}
