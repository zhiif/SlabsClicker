use crate::config::ClickPoint;
use std::sync::Arc;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateEllipticRgn, CreateFontW, CreatePen, CreateSolidBrush, DeleteObject,
    DrawTextW, Ellipse, EndPaint, InvalidateRect, SelectObject, SetBkMode, SetTextColor,
    SetWindowRgn, DT_CENTER, DT_SINGLELINE, DT_VCENTER, PAINTSTRUCT, PS_SOLID, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowLongW, GetWindowRect,
    RegisterClassW, SendMessageW, SetLayeredWindowAttributes, SetWindowLongW, SetWindowPos,
    ShowWindow, GWL_EXSTYLE, GWL_USERDATA, HTCAPTION, HTTRANSPARENT, HWND_TOPMOST, LWA_ALPHA,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_SHOWNOACTIVATE, WM_EXITSIZEMOVE, WM_LBUTTONDOWN,
    WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const MARKER_SIZE: i32 = 34;

struct MarkerData {
    id: u32,
    index: usize,
    running: bool,
    on_move: Arc<dyn Fn(u32, i32, i32) + Send + Sync>,
}

pub struct OverlayManager {
    markers: Vec<(u32, HWND)>,
    class_registered: bool,
}

impl OverlayManager {
    pub fn new() -> Self {
        Self {
            markers: Vec::new(),
            class_registered: false,
        }
    }

    fn ensure_class(&mut self) {
        if self.class_registered {
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(marker_wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: w!("SlabsClickerMarker"),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
        self.class_registered = true;
    }

    pub fn sync_markers(
        &mut self,
        show: bool,
        running: bool,
        points: &[ClickPoint],
        on_move: Arc<dyn Fn(u32, i32, i32) + Send + Sync>,
    ) {
        self.clear();
        if !show {
            return;
        }
        self.ensure_class();

        let enabled: Vec<_> = points.iter().filter(|p| p.enabled).collect();
        for (idx, pt) in enabled.iter().enumerate() {
            let data = Box::new(MarkerData {
                id: pt.id,
                index: idx + 1,
                running,
                on_move: on_move.clone(),
            });
            let data_ptr = Box::into_raw(data);

            unsafe {
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let mut ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
                if running {
                    ex_style |= WS_EX_TRANSPARENT;
                }
                let x = pt.x - MARKER_SIZE / 2;
                let y = pt.y - MARKER_SIZE / 2;
                let hwnd = CreateWindowExW(
                    ex_style,
                    w!("SlabsClickerMarker"),
                    w!(""),
                    WS_POPUP,
                    x,
                    y,
                    MARKER_SIZE,
                    MARKER_SIZE,
                    None,
                    None,
                    hinst,
                    None,
                )
                .unwrap_or_default();

                if hwnd.0 != std::ptr::null_mut() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                        hwnd,
                        GWL_USERDATA,
                        data_ptr as isize,
                    );
                    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 235, LWA_ALPHA);
                    let rgn = CreateEllipticRgn(0, 0, MARKER_SIZE + 1, MARKER_SIZE + 1);
                    SetWindowRgn(hwnd, rgn, true);
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    let _ = InvalidateRect(hwnd, None, true);
                    self.markers.push((pt.id, hwnd));
                } else {
                    drop(Box::from_raw(data_ptr));
                }
            }
        }
    }

    pub fn set_click_through(&self, running: bool) {
        for &(_id, hwnd) in &self.markers {
            unsafe {
                let mut ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if running {
                    ex |= WS_EX_TRANSPARENT.0;
                } else {
                    ex &= !WS_EX_TRANSPARENT.0;
                }
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex as i32);
                let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                    hwnd,
                    GWL_USERDATA,
                ) as *mut MarkerData;
                if !ptr.is_null() {
                    (*ptr).running = running;
                }
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                let _ = InvalidateRect(hwnd, None, true);
            }
        }
    }

    pub fn clear(&mut self) {
        for (_id, hwnd) in self.markers.drain(..) {
            unsafe {
                let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                    hwnd,
                    GWL_USERDATA,
                ) as *mut MarkerData;
                if !ptr.is_null() {
                    windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                        hwnd,
                        GWL_USERDATA,
                        0,
                    );
                    drop(Box::from_raw(ptr));
                }
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

impl Drop for OverlayManager {
    fn drop(&mut self) {
        self.clear();
    }
}

unsafe extern "system" fn marker_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
            ) as *mut MarkerData;
            if !ptr.is_null() && (*ptr).running {
                return LRESULT(HTTRANSPARENT as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
            ) as *mut MarkerData;
            if !ptr.is_null() && !(*ptr).running {
                let _ = ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(0));
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_EXITSIZEMOVE => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
            ) as *mut MarkerData;
            if !ptr.is_null() {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    let cx = (rc.left + rc.right) / 2;
                    let cy = (rc.top + rc.bottom) / 2;
                    ((*ptr).on_move)((*ptr).id, cx, cy);
                }
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWL_USERDATA,
            ) as *mut MarkerData;

            let (idx, is_run) = if !ptr.is_null() {
                ((*ptr).index, (*ptr).running)
            } else {
                (1, false)
            };

            let bg_color = COLORREF(0x00141010); // #101014 dark
            let border_color = if is_run {
                COLORREF(0x0099D334) // #34d399 emerald BGR
            } else {
                COLORREF(0x00FFFFFF) // #ffffff white
            };

            let brush = CreateSolidBrush(bg_color);
            let pen = CreatePen(PS_SOLID, 2, border_color);
            let old_b = SelectObject(hdc, brush);
            let old_p = SelectObject(hdc, pen);
            let _ = Ellipse(hdc, 1, 1, MARKER_SIZE - 1, MARKER_SIZE - 1);

            SetBkMode(hdc, TRANSPARENT);
            SetTextColor(hdc, border_color);
            let font = CreateFontW(
                16,
                0,
                0,
                0,
                700,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                w!("Segoe UI"),
            );
            let old_f = SelectObject(hdc, font);
            let mut label: Vec<u16> = idx.to_string().encode_utf16().collect();
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: MARKER_SIZE,
                bottom: MARKER_SIZE,
            };
            DrawTextW(
                hdc,
                &mut label,
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );

            SelectObject(hdc, old_f);
            SelectObject(hdc, old_b);
            SelectObject(hdc, old_p);
            let _ = DeleteObject(font);
            let _ = DeleteObject(brush);
            let _ = DeleteObject(pen);
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
