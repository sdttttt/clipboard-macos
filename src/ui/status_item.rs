//! 状态栏 target/action 控制器

use objc2::rc::Retained;
use objc2::{define_class, MainThreadMarker, MainThreadOnly};
use objc2::runtime::NSObject;

use super::with_borrow;

define_class!(
    /// status bar 按钮 / 表格双击的 target
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipStackController"]
    pub struct AppController;

    impl AppController {
        #[unsafe(method(togglePanel:))]
        unsafe fn toggle_panel(&self, _sender: *mut NSObject) {
            with_borrow(|s| {
                if let Some(s) = s {
                    s.toggle_panel();
                }
            });
        }

        #[unsafe(method(pasteSelected:))]
        unsafe fn paste_selected(&self, _sender: *mut NSObject) {
            with_borrow(|s| {
                if let Some(s) = s {
                    s.paste_selected();
                }
            });
        }
    }
);

pub fn create_controller(mtm: MainThreadMarker) -> Retained<AppController> {
    unsafe { objc2::msg_send![AppController::alloc(mtm), init] }
}
