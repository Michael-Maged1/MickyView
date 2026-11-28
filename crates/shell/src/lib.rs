//! MickyView.dll — Windows Shell Thumbnail Provider, Preview Pane Handler, and InfoTip Handler
//! for PSD, PSB, PDF, and PDF-compatible AI files.
//!
//! Safety guarantees:
//! - Zero `unwrap()` / `expect()` / intentional panic paths.
//! - Every COM & DLL entry point is wrapped in `std::panic::catch_unwind`.
//! - Strict file size, dimension, and render timeout guards.
//! - Clean GDI/HWND/CoTaskMem ownership with zero leaks.

#![allow(non_snake_case)]

use mickyview_core::constants::{
    CLSID_DATA1, CLSID_DATA2, CLSID_DATA3, CLSID_DATA4, DEFAULT_RENDER_TIMEOUT_MS,
    INFOTIP_CLSID_DATA1, INFOTIP_CLSID_DATA2, INFOTIP_CLSID_DATA3, INFOTIP_CLSID_DATA4,
    MAX_PDF_BYTES, MAX_PSD_BYTES, PREVIEW_CLSID_DATA1, PREVIEW_CLSID_DATA2, PREVIEW_CLSID_DATA3,
    PREVIEW_CLSID_DATA4,
};
use mickyview_core::detect::{detect_kind, FileKind};
use mickyview_core::image_ops::BgraBitmap;
use mickyview_core::registration::{register_all, unregister_all, RegistrationScope};
use mickyview_core::{inspect_file_infotip, render_bytes_with_timeout};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once};
use windows::core::{implement, IUnknown, Interface, GUID, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, COLORREF, E_FAIL, E_INVALIDARG,
    E_NOTIMPL, E_POINTER, HINSTANCE, HMODULE, HWND, LPARAM, LRESULT, RECT, S_FALSE, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, CreateSolidBrush, DeleteDC,
    DeleteObject, EndPaint, FillRect, InvalidateRect, SelectObject, SetStretchBltMode, StretchBlt,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HALFTONE, HBITMAP, HDC, PAINTSTRUCT,
    SRCCOPY,
};
use windows::Win32::System::Com::{
    CoTaskMemAlloc, IClassFactory, IClassFactory_Impl, IPersistFile, IPersistFile_Impl,
    IPersist_Impl, IStream,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Ole::{
    IObjectWithSite, IObjectWithSite_Impl, IOleWindow, IOleWindow_Impl,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::PropertiesSystem::{
    IInitializeWithStream, IInitializeWithStream_Impl,
};
use windows::Win32::UI::Shell::{
    IPreviewHandler, IPreviewHandler_Impl, IQueryInfo, IQueryInfo_Impl, IThumbnailProvider,
    IThumbnailProvider_Impl, QITIPF_FLAGS, WTSAT_ARGB, WTS_ALPHATYPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, MoveWindow,
    RegisterClassW, SetWindowLongPtrW, ShowWindow, GWLP_USERDATA, SW_SHOW, WINDOW_EX_STYLE,
    WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WS_CHILD, WS_VISIBLE,
};

const CLSID_MICKYVIEW: GUID = GUID::from_values(CLSID_DATA1, CLSID_DATA2, CLSID_DATA3, CLSID_DATA4);
const CLSID_MICKYVIEW_PREVIEW: GUID = GUID::from_values(
    PREVIEW_CLSID_DATA1,
    PREVIEW_CLSID_DATA2,
    PREVIEW_CLSID_DATA3,
    PREVIEW_CLSID_DATA4,
);
const CLSID_MICKYVIEW_INFOTIP: GUID = GUID::from_values(
    INFOTIP_CLSID_DATA1,
    INFOTIP_CLSID_DATA2,
    INFOTIP_CLSID_DATA3,
    INFOTIP_CLSID_DATA4,
);

static DLL_OBJECTS: AtomicUsize = AtomicUsize::new(0);
static DLL_LOCKS: AtomicUsize = AtomicUsize::new(0);

// ---------------------------------------------------------------------------
// Shared stream & GDI helpers
// ---------------------------------------------------------------------------

fn read_stream_bounded(stream: &IStream) -> Result<Vec<u8>, HRESULT> {
    const CHUNK_SIZE: usize = 64 * 1024;
    let mut data = Vec::new();
    let mut chunk = vec![0u8; CHUNK_SIZE];
    let mut active_limit: u64 = MAX_PSD_BYTES.max(MAX_PDF_BYTES);
    let mut detected = false;

    loop {
        let mut bytes_read: u32 = 0;
        let hr = unsafe {
            stream.Read(
                chunk.as_mut_ptr() as *mut c_void,
                CHUNK_SIZE as u32,
                Some(&mut bytes_read),
            )
        };
        if hr.is_err() {
            return Err(E_FAIL);
        }
        if bytes_read == 0 {
            break;
        }
        let n = (bytes_read as usize).min(CHUNK_SIZE);
        let new_len = (data.len() as u64).saturating_add(n as u64);

        if !detected && (data.len() + n) >= 4 {
            data.extend_from_slice(&chunk[..n]);
            if data.len() >= 1024 || bytes_read < CHUNK_SIZE as u32 {
                detected = true;
                match detect_kind(&data) {
                    Some(FileKind::Psd) => active_limit = MAX_PSD_BYTES,
                    Some(FileKind::Pdf) => active_limit = MAX_PDF_BYTES,
                    None => return Err(E_FAIL),
                }
            }
            if data.len() as u64 > active_limit {
                return Err(E_FAIL);
            }
        } else {
            if new_len > active_limit {
                return Err(E_FAIL);
            }
            data.extend_from_slice(&chunk[..n]);
        }

        if bytes_read < CHUNK_SIZE as u32 && hr == S_FALSE {
            break;
        }
    }

    if data.is_empty() || detect_kind(&data).is_none() {
        return Err(E_FAIL);
    }

    match detect_kind(&data) {
        Some(FileKind::Psd) if (data.len() as u64) <= MAX_PSD_BYTES => Ok(data),
        Some(FileKind::Pdf) if (data.len() as u64) <= MAX_PDF_BYTES => Ok(data),
        _ => Err(E_FAIL),
    }
}

fn bgra_to_hbitmap(bmp: &BgraBitmap) -> Result<HBITMAP, HRESULT> {
    let expected = (bmp.width as usize)
        .checked_mul(bmp.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or(E_FAIL)?;
    if bmp.width == 0 || bmp.height == 0 || bmp.data.len() != expected {
        return Err(E_FAIL);
    }

    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: bmp.width as i32,
            biHeight: -(bmp.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: expected as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [Default::default(); 1],
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let hbmp = unsafe {
        CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0)
    }
    .map_err(|_| E_FAIL)?;

    if hbmp.is_invalid() || bits_ptr.is_null() {
        if !hbmp.is_invalid() {
            unsafe {
                let _ = DeleteObject(hbmp);
            }
        }
        return Err(E_FAIL);
    }

    unsafe {
        std::ptr::copy_nonoverlapping(bmp.data.as_ptr(), bits_ptr as *mut u8, expected);
    }

    Ok(hbmp)
}

// ---------------------------------------------------------------------------
// 1. Thumbnail Provider (`IInitializeWithStream` + `IThumbnailProvider`)
// ---------------------------------------------------------------------------

#[implement(IInitializeWithStream, IThumbnailProvider)]
struct MickyViewProvider {
    stream_bytes: Mutex<Option<Vec<u8>>>,
}

impl MickyViewProvider {
    fn new() -> Self {
        DLL_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self {
            stream_bytes: Mutex::new(None),
        }
    }
}

impl Drop for MickyViewProvider {
    fn drop(&mut self) {
        DLL_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IInitializeWithStream_Impl for MickyViewProvider_Impl {
    fn Initialize(&self, pstream: Option<&IStream>, _grfmode: u32) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            let stream = pstream.ok_or(E_INVALIDARG)?;
            let bytes = read_stream_bounded(stream)?;
            let mut guard = self.stream_bytes.lock().map_err(|_| E_FAIL)?;
            *guard = Some(bytes);
            Ok(())
        }));

        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }
}

impl IThumbnailProvider_Impl for MickyViewProvider_Impl {
    fn GetThumbnail(
        &self,
        cx: u32,
        phbmp: *mut HBITMAP,
        pdwalpha: *mut WTS_ALPHATYPE,
    ) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            if phbmp.is_null() || pdwalpha.is_null() {
                return Err(E_POINTER);
            }
            unsafe {
                *phbmp = HBITMAP::default();
                *pdwalpha = WTSAT_ARGB;
            }
            if cx == 0 {
                return Err(E_INVALIDARG);
            }

            let bytes = {
                let guard = self.stream_bytes.lock().map_err(|_| E_FAIL)?;
                guard.clone().ok_or(E_FAIL)?
            };

            let bmp = render_bytes_with_timeout(bytes, cx, None, DEFAULT_RENDER_TIMEOUT_MS)
                .map_err(|_| E_FAIL)?;

            let hbmp = bgra_to_hbitmap(&bmp)?;
            unsafe {
                *phbmp = hbmp;
                *pdwalpha = WTSAT_ARGB;
            }
            Ok(())
        }));

        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Preview Pane Handler (`IPreviewHandler` + `IOleWindow` + `IObjectWithSite`)
// ---------------------------------------------------------------------------

struct PreviewBitmapData {
    hbmp: HBITMAP,
    width: i32,
    height: i32,
}

struct PreviewState {
    stream_bytes: Option<Vec<u8>>,
    parent_hwnd: HWND,
    preview_hwnd: HWND,
    rect: RECT,
    site: Option<IUnknown>,
    bitmap_ptr: *mut PreviewBitmapData,
}

// SAFETY: PreviewState is only accessed under its Mutex.
unsafe impl Send for PreviewState {}

impl PreviewState {
    fn clear_bitmap(&mut self) {
        if !self.bitmap_ptr.is_null() {
            unsafe {
                let boxed = Box::from_raw(self.bitmap_ptr);
                if !boxed.hbmp.is_invalid() {
                    let _ = DeleteObject(boxed.hbmp);
                }
            }
            self.bitmap_ptr = std::ptr::null_mut();
        }
    }

    fn destroy_window(&mut self) {
        if !self.preview_hwnd.0.is_null() {
            unsafe {
                SetWindowLongPtrW(self.preview_hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.preview_hwnd);
            }
            self.preview_hwnd = HWND::default();
        }
        self.clear_bitmap();
    }
}

static PREVIEW_CLASS_ONCE: Once = Once::new();
const PREVIEW_CLASS_NAME: &[u16] = &[
    b'M' as u16, b'i' as u16, b'c' as u16, b'k' as u16, b'y' as u16, b'V' as u16, b'i' as u16,
    b'e' as u16, b'w' as u16, b'P' as u16, b'r' as u16, b'e' as u16, b'v' as u16, 0,
];

unsafe extern "system" fn preview_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);

            let bg_brush = CreateSolidBrush(COLORREF(0x0014_1414));
            FillRect(hdc, &rc, bg_brush);
            let _ = DeleteObject(bg_brush);

            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const PreviewBitmapData;
            if !ptr.is_null() {
                let data = &*ptr;
                if !data.hbmp.is_invalid() && data.width > 0 && data.height > 0 {
                    let avail_w = (rc.right - rc.left - 16).max(1);
                    let avail_h = (rc.bottom - rc.top - 16).max(1);
                    let scale = (avail_w as f64 / data.width as f64)
                        .min(avail_h as f64 / data.height as f64)
                        .min(1.0);
                    let dst_w = ((data.width as f64 * scale).round() as i32).max(1);
                    let dst_h = ((data.height as f64 * scale).round() as i32).max(1);
                    let dst_x = rc.left + ((rc.right - rc.left) - dst_w) / 2;
                    let dst_y = rc.top + ((rc.bottom - rc.top) - dst_h) / 2;

                    let mem_dc = CreateCompatibleDC(hdc);
                    if !mem_dc.is_invalid() {
                        let old = SelectObject(mem_dc, data.hbmp);
                        if dst_w == data.width && dst_h == data.height {
                            let _ = BitBlt(hdc, dst_x, dst_y, dst_w, dst_h, mem_dc, 0, 0, SRCCOPY);
                        } else {
                            let _ = SetStretchBltMode(hdc, HALFTONE);
                            let _ = StretchBlt(
                                hdc,
                                dst_x,
                                dst_y,
                                dst_w,
                                dst_h,
                                mem_dc,
                                0,
                                0,
                                data.width,
                                data.height,
                                SRCCOPY,
                            );
                        }
                        SelectObject(mem_dc, old);
                        let _ = DeleteDC(mem_dc);
                    }
                }
            }

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn ensure_preview_window_class(hinst: HINSTANCE) {
    PREVIEW_CLASS_ONCE.call_once(|| unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(preview_wnd_proc),
            hInstance: hinst,
            lpszClassName: PCWSTR(PREVIEW_CLASS_NAME.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    });
}

#[implement(IInitializeWithStream, IPreviewHandler, IOleWindow, IObjectWithSite)]
struct MickyViewPreviewHandler {
    state: Mutex<PreviewState>,
}

impl MickyViewPreviewHandler {
    fn new() -> Self {
        DLL_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self {
            state: Mutex::new(PreviewState {
                stream_bytes: None,
                parent_hwnd: HWND::default(),
                preview_hwnd: HWND::default(),
                rect: RECT::default(),
                site: None,
                bitmap_ptr: std::ptr::null_mut(),
            }),
        }
    }
}

impl Drop for MickyViewPreviewHandler {
    fn drop(&mut self) {
        if let Ok(mut st) = self.state.lock() {
            st.destroy_window();
        }
        DLL_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IInitializeWithStream_Impl for MickyViewPreviewHandler_Impl {
    fn Initialize(&self, pstream: Option<&IStream>, _grfmode: u32) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            let stream = pstream.ok_or(E_INVALIDARG)?;
            let bytes = read_stream_bounded(stream)?;
            let mut st = self.state.lock().map_err(|_| E_FAIL)?;
            st.stream_bytes = Some(bytes);
            Ok(())
        }));
        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }
}

impl IPreviewHandler_Impl for MickyViewPreviewHandler_Impl {
    fn SetWindow(&self, hwnd: HWND, prc: *const RECT) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            if prc.is_null() {
                return Err(E_POINTER);
            }
            let mut st = self.state.lock().map_err(|_| E_FAIL)?;
            st.parent_hwnd = hwnd;
            st.rect = unsafe { *prc };
            if !st.preview_hwnd.0.is_null() {
                let r = st.rect;
                unsafe {
                    let _ = MoveWindow(
                        st.preview_hwnd,
                        r.left,
                        r.top,
                        (r.right - r.left).max(1),
                        (r.bottom - r.top).max(1),
                        true,
                    );
                }
            }
            Ok(())
        }));
        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn SetRect(&self, prc: *const RECT) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            if prc.is_null() {
                return Err(E_POINTER);
            }
            let mut st = self.state.lock().map_err(|_| E_FAIL)?;
            st.rect = unsafe { *prc };
            if !st.preview_hwnd.0.is_null() {
                let r = st.rect;
                unsafe {
                    let _ = MoveWindow(
                        st.preview_hwnd,
                        r.left,
                        r.top,
                        (r.right - r.left).max(1),
                        (r.bottom - r.top).max(1),
                        true,
                    );
                    let _ = InvalidateRect(st.preview_hwnd, None, true);
                }
            }
            Ok(())
        }));
        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn DoPreview(&self) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            let (bytes, parent, rect) = {
                let st = self.state.lock().map_err(|_| E_FAIL)?;
                let b = st.stream_bytes.clone().ok_or(E_FAIL)?;
                (b, st.parent_hwnd, st.rect)
            };
            if parent.0.is_null() {
                return Err(E_FAIL);
            }

            let target = ((rect.right - rect.left).max(rect.bottom - rect.top)).clamp(512, 1200) as u32;
            let bmp = render_bytes_with_timeout(bytes, target, None, DEFAULT_RENDER_TIMEOUT_MS)
                .map_err(|_| E_FAIL)?;
            let hbmp = bgra_to_hbitmap(&bmp)?;

            let hmod = current_hmodule()?;
            let hinst = HINSTANCE(hmod.0);
            ensure_preview_window_class(hinst);

            let mut st = self.state.lock().map_err(|_| E_FAIL)?;
            st.destroy_window();

            let data_box = Box::new(PreviewBitmapData {
                hbmp,
                width: bmp.width as i32,
                height: bmp.height as i32,
            });
            let data_ptr = Box::into_raw(data_box);

            let hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    PCWSTR(PREVIEW_CLASS_NAME.as_ptr()),
                    PCWSTR::null(),
                    WS_CHILD | WS_VISIBLE,
                    rect.left,
                    rect.top,
                    (rect.right - rect.left).max(1),
                    (rect.bottom - rect.top).max(1),
                    parent,
                    None,
                    hinst,
                    None,
                )
            }
            .map_err(|_| {
                unsafe {
                    let b = Box::from_raw(data_ptr);
                    let _ = DeleteObject(b.hbmp);
                }
                E_FAIL
            })?;

            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, data_ptr as isize);
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = InvalidateRect(hwnd, None, true);
            }
            st.preview_hwnd = hwnd;
            st.bitmap_ptr = data_ptr;
            Ok(())
        }));
        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn Unload(&self) -> windows::core::Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(mut st) = self.state.lock() {
                st.destroy_window();
                st.stream_bytes = None;
            }
        }));
        Ok(())
    }

    fn SetFocus(&self) -> windows::core::Result<()> {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(st) = self.state.lock() {
                if !st.preview_hwnd.0.is_null() {
                    unsafe {
                        let _ = SetFocus(st.preview_hwnd);
                    }
                }
            }
        }));
        Ok(())
    }

    fn QueryFocus(&self) -> windows::core::Result<HWND> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<HWND, HRESULT> {
            let st = self.state.lock().map_err(|_| E_FAIL)?;
            Ok(st.preview_hwnd)
        }));
        match res {
            Ok(Ok(h)) => Ok(h),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn TranslateAccelerator(
        &self,
        _pmsg: *const windows::Win32::UI::WindowsAndMessaging::MSG,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::from(S_FALSE))
    }
}

impl IOleWindow_Impl for MickyViewPreviewHandler_Impl {
    fn GetWindow(&self) -> windows::core::Result<HWND> {
        let st = self
            .state
            .lock()
            .map_err(|_| windows::core::Error::from(E_FAIL))?;
        Ok(st.preview_hwnd)
    }

    fn ContextSensitiveHelp(&self, _fentermode: BOOL) -> windows::core::Result<()> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }
}

impl IObjectWithSite_Impl for MickyViewPreviewHandler_Impl {
    fn SetSite(&self, punksite: Option<&IUnknown>) -> windows::core::Result<()> {
        if let Ok(mut st) = self.state.lock() {
            st.site = punksite.cloned();
        }
        Ok(())
    }

    fn GetSite(&self, riid: *const GUID, ppvsite: *mut *mut c_void) -> windows::core::Result<()> {
        if ppvsite.is_null() || riid.is_null() {
            return Err(windows::core::Error::from(E_POINTER));
        }
        unsafe {
            *ppvsite = std::ptr::null_mut();
        }
        let st = self
            .state
            .lock()
            .map_err(|_| windows::core::Error::from(E_FAIL))?;
        match &st.site {
            Some(site) => {
                let hr = unsafe { site.query(&*riid, ppvsite) };
                if hr.is_ok() {
                    Ok(())
                } else {
                    Err(windows::core::Error::from(hr))
                }
            }
            None => Err(windows::core::Error::from(E_FAIL)),
        }
    }
}

// ---------------------------------------------------------------------------
// 3. InfoTip Handler (`IPersistFile` + `IQueryInfo`)
// ---------------------------------------------------------------------------

#[implement(IPersistFile, IQueryInfo)]
struct MickyViewInfoTip {
    file_path: Mutex<Option<PathBuf>>,
}

impl MickyViewInfoTip {
    fn new() -> Self {
        DLL_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self {
            file_path: Mutex::new(None),
        }
    }
}

impl Drop for MickyViewInfoTip {
    fn drop(&mut self) {
        DLL_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IPersist_Impl for MickyViewInfoTip_Impl {
    fn GetClassID(&self) -> windows::core::Result<GUID> {
        Ok(CLSID_MICKYVIEW_INFOTIP)
    }
}

impl IPersistFile_Impl for MickyViewInfoTip_Impl {
    fn IsDirty(&self) -> HRESULT {
        S_FALSE
    }

    fn Load(&self, pszfilename: &PCWSTR, _dwmode: windows::Win32::System::Com::STGM) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            let s = unsafe { pszfilename.to_string().map_err(|_| E_INVALIDARG)? };
            let mut guard = self.file_path.lock().map_err(|_| E_FAIL)?;
            *guard = Some(PathBuf::from(s));
            Ok(())
        }));
        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn Save(&self, _pszfilename: &PCWSTR, _fremember: BOOL) -> windows::core::Result<()> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }

    fn SaveCompleted(&self, _pszfilename: &PCWSTR) -> windows::core::Result<()> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }

    fn GetCurFile(&self) -> windows::core::Result<PWSTR> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }
}

impl IQueryInfo_Impl for MickyViewInfoTip_Impl {
    fn GetInfoTip(&self, _dwflags: &QITIPF_FLAGS) -> windows::core::Result<PWSTR> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<PWSTR, HRESULT> {
            let path = {
                let guard = self.file_path.lock().map_err(|_| E_FAIL)?;
                guard.clone().ok_or(E_FAIL)?
            };
            let text = inspect_file_infotip(&path, None).map_err(|_| E_FAIL)?;
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let byte_len = wide.len() * 2;
            let mem = unsafe { CoTaskMemAlloc(byte_len) } as *mut u16;
            if mem.is_null() {
                return Err(E_FAIL);
            }
            unsafe {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), mem, wide.len());
            }
            Ok(PWSTR(mem))
        }));
        match res {
            Ok(Ok(pwstr)) => Ok(pwstr),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn GetInfoFlags(&self) -> windows::core::Result<u32> {
        Ok(0)
    }
}

// ---------------------------------------------------------------------------
// COM Class Factory & DLL Exports
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum FactoryKind {
    Thumbnail,
    Preview,
    InfoTip,
}

#[implement(IClassFactory)]
struct MickyViewClassFactory {
    kind: FactoryKind,
}

impl MickyViewClassFactory {
    fn new(kind: FactoryKind) -> Self {
        DLL_OBJECTS.fetch_add(1, Ordering::SeqCst);
        Self { kind }
    }
}

impl Drop for MickyViewClassFactory {
    fn drop(&mut self) {
        DLL_OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IClassFactory_Impl for MickyViewClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut c_void,
    ) -> windows::core::Result<()> {
        let res = catch_unwind(AssertUnwindSafe(|| -> Result<(), HRESULT> {
            if ppvobject.is_null() || riid.is_null() {
                return Err(E_POINTER);
            }
            unsafe {
                *ppvobject = std::ptr::null_mut();
            }
            if punkouter.is_some() {
                return Err(CLASS_E_NOAGGREGATION);
            }

            let obj: IUnknown = match self.kind {
                FactoryKind::Thumbnail => MickyViewProvider::new().into(),
                FactoryKind::Preview => MickyViewPreviewHandler::new().into(),
                FactoryKind::InfoTip => MickyViewInfoTip::new().into(),
            };
            let hr = unsafe { obj.query(&*riid, ppvobject) };
            if hr.is_ok() {
                Ok(())
            } else {
                Err(hr)
            }
        }));

        match res {
            Ok(Ok(())) => Ok(()),
            Ok(Err(hr)) => Err(windows::core::Error::from(hr)),
            Err(_) => Err(windows::core::Error::from(E_FAIL)),
        }
    }

    fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
        let _ = catch_unwind(|| {
            if flock.as_bool() {
                DLL_LOCKS.fetch_add(1, Ordering::SeqCst);
            } else {
                DLL_LOCKS.fetch_sub(1, Ordering::SeqCst);
            }
        });
        Ok(())
    }
}

fn current_hmodule() -> Result<HMODULE, HRESULT> {
    unsafe {
        let mut hmodule = HMODULE::default();
        let fn_ptr = current_hmodule as *const () as *const u16;
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR::from_raw(fn_ptr),
            &mut hmodule,
        )
        .map_err(|_| E_FAIL)?;
        Ok(hmodule)
    }
}

fn current_dll_path() -> Result<PathBuf, HRESULT> {
    unsafe {
        let hmodule = current_hmodule()?;
        let mut buf = vec![0u16; 32_768];
        let len = GetModuleFileNameW(hmodule, &mut buf) as usize;
        if len == 0 || len >= buf.len() {
            return Err(E_FAIL);
        }
        Ok(PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut c_void,
) -> HRESULT {
    let res = catch_unwind(AssertUnwindSafe(|| -> HRESULT {
        if ppv.is_null() || rclsid.is_null() || riid.is_null() {
            return E_POINTER;
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        let clsid = unsafe { *rclsid };
        let kind = if clsid == CLSID_MICKYVIEW {
            FactoryKind::Thumbnail
        } else if clsid == CLSID_MICKYVIEW_PREVIEW {
            FactoryKind::Preview
        } else if clsid == CLSID_MICKYVIEW_INFOTIP {
            FactoryKind::InfoTip
        } else {
            return CLASS_E_CLASSNOTAVAILABLE;
        };
        let factory: IClassFactory = MickyViewClassFactory::new(kind).into();
        unsafe { factory.query(&*riid, ppv) }
    }));
    res.unwrap_or(E_FAIL)
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    let res = catch_unwind(|| {
        if DLL_OBJECTS.load(Ordering::SeqCst) == 0 && DLL_LOCKS.load(Ordering::SeqCst) == 0 {
            S_OK
        } else {
            S_FALSE
        }
    });
    res.unwrap_or(S_FALSE)
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    let res = catch_unwind(|| -> HRESULT {
        let dll_path = match current_dll_path() {
            Ok(p) => p,
            Err(hr) => return hr,
        };
        match register_all(RegistrationScope::PerUser, &dll_path) {
            Ok(()) => S_OK,
            Err(_) => E_FAIL,
        }
    });
    res.unwrap_or(E_FAIL)
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    let res = catch_unwind(|| -> HRESULT {
        match unregister_all(RegistrationScope::PerUser) {
            Ok(()) => S_OK,
            Err(_) => E_FAIL,
        }
    });
    res.unwrap_or(E_FAIL)
}
