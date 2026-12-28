use crate::config::AppConfig;
use rand::Rng;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSE_EVENT_FLAGS, MOUSEINPUT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

#[derive(Clone)]
pub struct ClickerEngine {
    pub running: Arc<AtomicBool>,
    pub total_clicks: Arc<AtomicU64>,
    pub config: Arc<Mutex<AppConfig>>,
}

impl ClickerEngine {
    pub fn new(config: Arc<Mutex<AppConfig>>) -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            total_clicks: Arc::new(AtomicU64::new(0)),
            config,
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn toggle(&self, on_state_change: Arc<dyn Fn(bool) + Send + Sync>) -> bool {
        if self.is_running() {
            self.stop(on_state_change);
            false
        } else {
            self.start(on_state_change);
            true
        }
    }

    pub fn stop(&self, on_state_change: Arc<dyn Fn(bool) + Send + Sync>) {
        if self.running.swap(false, Ordering::SeqCst) {
            on_state_change(false);
        }
    }

    pub fn start(&self, on_state_change: Arc<dyn Fn(bool) + Send + Sync>) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        on_state_change(true);

        let running = self.running.clone();
        let total_clicks = self.total_clicks.clone();
        let config = self.config.clone();

        thread::spawn(move || {
            // Give the UI thread a moment to switch overlay markers to click-through
            thread::sleep(Duration::from_millis(30));
            let mut rng = rand::thread_rng();
            let mut count: u32 = 0;

            loop {
                if !running.load(Ordering::SeqCst) {
                    break;
                }

                let cfg = config.lock().unwrap().clone();

                if cfg.mode == "multi" {
                    let enabled_pts: Vec<_> =
                        cfg.multi.points.into_iter().filter(|p| p.enabled).collect();
                    if enabled_pts.is_empty() {
                        break;
                    }

                    for pt in &enabled_pts {
                        if !running.load(Ordering::SeqCst) {
                            break;
                        }
                        unsafe {
                            let _ = SetCursorPos(pt.x, pt.y);
                        }
                        thread::sleep(Duration::from_millis(5));
                        perform_click(&pt.button, &pt.click_type);
                        total_clicks.fetch_add(1, Ordering::Relaxed);

                        let jitter = if cfg.multi.jitter_ms > 0 {
                            rng.gen_range(0..=cfg.multi.jitter_ms)
                        } else {
                            0
                        };
                        if !sleep_interruptible(pt.delay_ms.max(5) + jitter, &running) {
                            break;
                        }
                    }

                    count += 1;
                    if cfg.multi.loop_mode == "count" && count >= cfg.multi.loop_count.max(1) {
                        break;
                    }
                } else {
                    if cfg.single.pos_mode == "fixed" {
                        unsafe {
                            let _ = SetCursorPos(cfg.single.x, cfg.single.y);
                        }
                        thread::sleep(Duration::from_millis(2));
                    }

                    perform_click(&cfg.single.button, &cfg.single.click_type);
                    total_clicks.fetch_add(1, Ordering::Relaxed);
                    count += 1;

                    if cfg.single.repeat_mode == "count" && count >= cfg.single.repeat_count.max(1) {
                        break;
                    }

                    let jitter = if cfg.single.jitter_ms > 0 {
                        rng.gen_range(0..=cfg.single.jitter_ms)
                    } else {
                        0
                    };
                    if !sleep_interruptible(cfg.single.interval_ms.max(1) + jitter, &running) {
                        break;
                    }
                }
            }

            if running.swap(false, Ordering::SeqCst) {
                on_state_change(false);
            }
        });
    }
}

fn sleep_interruptible(ms: u64, running: &AtomicBool) -> bool {
    let start = Instant::now();
    let target = Duration::from_millis(ms);
    while running.load(Ordering::SeqCst) {
        let elapsed = start.elapsed();
        if elapsed >= target {
            return true;
        }
        let rem = target - elapsed;
        thread::sleep(rem.min(Duration::from_millis(12)));
    }
    false
}

fn perform_click(button: &str, click_type: &str) {
    let (down, up): (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) = match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };

    send_mouse_pair(down, up);
    if click_type == "double" {
        thread::sleep(Duration::from_millis(18));
        send_mouse_pair(down, up);
    }
}

fn send_mouse_pair(down: MOUSE_EVENT_FLAGS, up: MOUSE_EVENT_FLAGS) {
    let inputs = [
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: down,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: up,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    unsafe {
        SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

pub fn get_cursor_pos() -> (i32, i32) {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    (pt.x, pt.y)
}
