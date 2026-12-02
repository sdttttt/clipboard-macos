//! 状态栏图标(NSStatusItem)+ target/action 控制器

use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2::runtime::NSObject;
use objc2_app_kit::{NSImage, NSStatusBar, NSStatusBarButton, NSStatusItem};
use objc2_foundation::NSString;

use super::on_toggle_hotkey;

define_class!(
    /// 状态栏按钮的 target(unsafe unretained,须永久保活)
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClipStackController"]
    pub struct AppController;

    impl AppController {
        #[unsafe(method(togglePanel:))]
        unsafe fn toggle_panel(&self, _sender: *mut NSObject) {
            on_toggle_hotkey();
        }
    }
);

/// 创建状态栏图标(SF Symbol)并接上 toggle;controller 已 forget 保活
pub fn create_status_item(mtm: MainThreadMarker) -> Retained<NSStatusItem> {
    unsafe {
        let controller: Retained<AppController> =
            msg_send![AppController::alloc(mtm), init];
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-2.0);
        let button: Retained<NSStatusBarButton> = item.button(mtm).expect("status button");
        let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("clipboard"),
            None,
        );
        if let Some(icon) = icon {
            button.setImage(Some(&icon));
        } else {
            button.setTitle(&NSString::from_str("C"));
        }
        button.setTarget(Some(&controller));
        button.setAction(Some(objc2::sel!(togglePanel:)));
        // NSButton 的 target 是 unsafe unretained,controller 必须永久保活
        std::mem::forget(controller);
        item
    }
}
