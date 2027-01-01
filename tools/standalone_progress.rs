// SPDX-License-Identifier: GPL-3.0-only

#[cfg(target_os = "linux")]
use std::io::IsTerminal;

pub struct Progress {
    #[cfg(target_os = "linux")]
    window: Option<linux::Window>,
}

impl Progress {
    pub fn start() -> Self {
        eprintln!("Fractal Editor: preparing first launch. This may take several minutes.");
        Self {
            #[cfg(target_os = "linux")]
            window: if !std::io::stderr().is_terminal() {
                match linux::Window::open() {
                    Ok(window) => Some(window),
                    Err(error) => {
                        eprintln!("Could not show first-run progress window: {error}");
                        None
                    }
                }
            } else {
                None
            },
        }
    }

    pub fn update(&mut self, message: &str) {
        eprintln!("Fractal Editor: {message}");
        #[cfg(target_os = "linux")]
        if let Some(window) = &mut self.window {
            window.send(linux::Message::Update(message.to_owned()));
        }
    }

    pub fn has_window(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.window.is_some();
        #[cfg(not(target_os = "linux"))]
        false
    }

    pub fn finish(&mut self) {
        #[cfg(target_os = "linux")]
        if let Some(window) = self.window.take() {
            window.close(linux::Message::Finish);
        }
    }

    pub fn fail(&mut self, error: &str) {
        #[cfg(target_os = "linux")]
        if let Some(window) = self.window.take() {
            window.close(linux::Message::Error(error.to_owned()));
        }
        #[cfg(not(target_os = "linux"))]
        let _ = error;
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        ffi::{CString, c_char, c_int, c_uint, c_void},
        io::{self, Write},
        process::{Child, Command, Stdio},
        ptr,
        sync::mpsc::{self, Receiver, Sender},
        thread::{self, JoinHandle},
        time::Duration,
    };

    #[link(name = "dl")]
    unsafe extern "C" {
        fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub enum Message {
        Update(String),
        Finish,
        Error(String),
    }

    pub enum Window {
        Gtk {
            sender: Sender<Message>,
            thread: JoinHandle<()>,
        },
        Helper {
            program: &'static str,
            child: Child,
        },
    }

    impl Window {
        pub fn open() -> io::Result<Self> {
            match Self::open_gtk() {
                Ok(window) => Ok(window),
                Err(gtk_error) => Self::open_helper()
                    .map_err(|error| io::Error::other(format!("{gtk_error}; {error}"))),
            }
        }

        // Covers systems such as NixOS where GTK is not on the default library path.
        fn open_helper() -> io::Result<Self> {
            for program in ["zenity", "yad"] {
                let child = Command::new(program)
                    .args([
                        "--progress",
                        "--pulsate",
                        "--no-cancel",
                        "--auto-close",
                        "--title=Fractal Editor - First launch",
                        "--width=440",
                        "--text=Preparing first launch. This may take several minutes.",
                    ])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                if let Ok(child) = child {
                    return Ok(Self::Helper { program, child });
                }
            }
            Err(io::Error::other("neither zenity nor yad is installed"))
        }

        fn open_gtk() -> io::Result<Self> {
            let (sender, receiver) = mpsc::channel();
            let (ready_sender, ready_receiver) = mpsc::sync_channel(1);
            let thread = thread::spawn(move || {
                // GTK is loaded at runtime so the launcher still works without GTK installed.
                let result = unsafe { show(receiver, ready_sender.clone()) };
                if let Err(error) = result {
                    let _ = ready_sender.send(Err(error));
                }
            });
            match ready_receiver.recv() {
                Ok(Ok(())) => Ok(Self::Gtk { sender, thread }),
                Ok(Err(error)) => {
                    let _ = thread.join();
                    Err(error)
                }
                Err(error) => {
                    let _ = thread.join();
                    Err(io::Error::other(error))
                }
            }
        }

        pub fn send(&mut self, message: Message) {
            match self {
                Self::Gtk { sender, .. } => {
                    if let Err(error) = sender.send(message) {
                        eprintln!("Could not update first-run progress window: {error}");
                    }
                }
                Self::Helper { child, .. } => {
                    if let (Message::Update(text), Some(stdin)) = (message, child.stdin.as_mut()) {
                        let _ = writeln!(stdin, "#{}", text.replace('\n', " "));
                    }
                }
            }
        }

        pub fn close(self, message: Message) {
            match self {
                Self::Gtk { sender, thread } => {
                    if sender.send(message).is_err() || thread.join().is_err() {
                        eprintln!("First-run progress window stopped unexpectedly");
                    }
                }
                Self::Helper { program, mut child } => {
                    drop(child.stdin.take());
                    if let Message::Error(error) = message {
                        let _ = child.kill();
                        let _ = Command::new(program)
                            .args(["--error", "--title=Fractal Editor"])
                            .arg(format!("--text={error}"))
                            .status();
                    }
                    let _ = child.wait();
                }
            }
        }
    }

    unsafe fn show(
        receiver: Receiver<Message>,
        ready: mpsc::SyncSender<io::Result<()>>,
    ) -> io::Result<()> {
        let gtk = unsafe { dlopen(c"libgtk-3.so.0".as_ptr(), 2) };
        if gtk.is_null() {
            return Err(io::Error::other("GTK 3 is not installed"));
        }
        macro_rules! function {
            ($name:literal, $signature:ty) => {{
                let symbol = unsafe { dlsym(gtk, concat!($name, "\0").as_ptr().cast()) };
                if symbol.is_null() {
                    return Err(io::Error::other(concat!("Missing GTK function: ", $name)));
                }
                unsafe { std::mem::transmute::<*mut c_void, $signature>(symbol) }
            }};
        }

        type Widget = *mut c_void;
        let init = function!(
            "gtk_init_check",
            unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int
        );
        let window_new = function!("gtk_window_new", unsafe extern "C" fn(c_int) -> Widget);
        let set_title = function!(
            "gtk_window_set_title",
            unsafe extern "C" fn(Widget, *const c_char)
        );
        let set_size = function!(
            "gtk_window_set_default_size",
            unsafe extern "C" fn(Widget, c_int, c_int)
        );
        let set_position = function!(
            "gtk_window_set_position",
            unsafe extern "C" fn(Widget, c_int)
        );
        let set_deletable = function!(
            "gtk_window_set_deletable",
            unsafe extern "C" fn(Widget, c_int)
        );
        let box_new = function!("gtk_box_new", unsafe extern "C" fn(c_int, c_int) -> Widget);
        let add = function!("gtk_container_add", unsafe extern "C" fn(Widget, Widget));
        let set_border = function!(
            "gtk_container_set_border_width",
            unsafe extern "C" fn(Widget, c_uint)
        );
        let label_new = function!(
            "gtk_label_new",
            unsafe extern "C" fn(*const c_char) -> Widget
        );
        let label_set = function!(
            "gtk_label_set_text",
            unsafe extern "C" fn(Widget, *const c_char)
        );
        let bar_new = function!("gtk_progress_bar_new", unsafe extern "C" fn() -> Widget);
        let pulse = function!("gtk_progress_bar_pulse", unsafe extern "C" fn(Widget));
        let pack = function!(
            "gtk_box_pack_start",
            unsafe extern "C" fn(Widget, Widget, c_int, c_int, c_uint)
        );
        let show_all = function!("gtk_widget_show_all", unsafe extern "C" fn(Widget));
        let pending = function!("gtk_events_pending", unsafe extern "C" fn() -> c_int);
        let iterate = function!(
            "gtk_main_iteration_do",
            unsafe extern "C" fn(c_int) -> c_int
        );
        let destroy = function!("gtk_widget_destroy", unsafe extern "C" fn(Widget));
        let dialog_new = function!(
            "gtk_message_dialog_new",
            unsafe extern "C" fn(Widget, c_int, c_int, c_int, *const c_char, ...) -> Widget
        );
        let dialog_run = function!("gtk_dialog_run", unsafe extern "C" fn(Widget) -> c_int);

        unsafe {
            if init(ptr::null_mut(), ptr::null_mut()) == 0 {
                return Err(io::Error::other("Cannot open a graphical display"));
            }
            let window = window_new(0);
            set_title(window, c"Fractal Editor - First launch".as_ptr());
            set_size(window, 440, 110);
            set_position(window, 1);
            set_deletable(window, 0);
            let content = box_new(1, 12);
            set_border(content, 20);
            let label =
                label_new(c"Preparing first launch. This may take several minutes.".as_ptr());
            let bar = bar_new();
            pack(content, label, 0, 0, 0);
            pack(content, bar, 0, 0, 0);
            add(window, content);
            show_all(window);
            while pending() != 0 {
                iterate(0);
            }
            let _ = ready.send(Ok(()));
            loop {
                while pending() != 0 {
                    iterate(0);
                }
                pulse(bar);
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(Message::Update(text)) => {
                        let text = CString::new(text.replace('\0', "")).unwrap();
                        label_set(label, text.as_ptr());
                    }
                    Ok(Message::Error(error)) => {
                        let error = CString::new(error.replace('\0', "")).unwrap();
                        let dialog = dialog_new(window, 1, 3, 2, c"%s".as_ptr(), error.as_ptr());
                        dialog_run(dialog);
                        destroy(dialog);
                        break;
                    }
                    Ok(Message::Finish) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
            destroy(window);
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        #[ignore = "requires a graphical desktop with GTK 3"]
        fn shows_updates_and_closes() {
            let mut window = Window::open().unwrap();
            window.send(Message::Update("Building the editor...".to_owned()));
            thread::sleep(Duration::from_secs(3));
            window.close(Message::Finish);
        }
    }
}
