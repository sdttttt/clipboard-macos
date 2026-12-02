//! GPUI 混合架构 spike:验证四个接缝点
//!
//! 1. Carbon 热键参数扫描(定位主项目 RegisterEventHotKey -50 的原因)
//! 2. GPUI PopUp 窗口(NonactivatingPanel + 毛玻璃)+ NSStatusItem 共存
//! 3. 运行时切换激活策略为 Accessory(LSUIElement 行为)
//! 4. 经 NSApp.windows 找 GPUIPanel 实例,锚定状态栏图标下方

use objc2::rc::Retained;
use objc2::{define_class, msg_send, ClassType, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSImage, NSPanel, NSStatusBar,
    NSStatusBarButton, NSStatusItem, NSWindow,
};
use objc2_foundation::{NSObjectNSScriptClassDescription, NSString};
use objc2::runtime::NSObject;

// ---------------- Carbon 热键 ----------------

mod carbon {
    use std::ffi::c_void;
    pub type OSStatus = i32;
    type EventTargetRef = *mut c_void;
    type EventHandlerRef = *mut c_void;
    type EventHotKeyRef = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct EventHotKeyID {
        pub signature: u32,
        pub id: u32,
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        pub fn GetApplicationEventTarget() -> EventTargetRef;
        pub fn GetEventMonitorTarget() -> EventTargetRef;
        pub fn RegisterEventHotKey(
            key_code: u32,
            modifiers: u32,
            hot_key_id: EventHotKeyID,
            target: EventTargetRef,
            options: u32,
            out_ref: *mut EventHotKeyRef,
        ) -> OSStatus;
    }

    pub const OPTION_KEY: u32 = 0x0800;
}

/// status item 保活 + 状态栏按钮 frame(布局完成后延迟填充)
thread_local! {
    static STATUS_ITEM: std::cell::RefCell<Option<Retained<NSStatusItem>>> =
        const { std::cell::RefCell::new(None) };
    static BUTTON_FRAME: std::cell::RefCell<Option<objc2_foundation::NSRect>> =
        const { std::cell::RefCell::new(None) };
}

fn set_status_item(item: Retained<NSStatusItem>) {
    STATUS_ITEM.with(|c| *c.borrow_mut() = Some(item));
}

/// 启动时状态栏窗口尚未布局(frame 为 0),延迟 1 秒填充
fn remember_button_frame() {
    let Some(f) = STATUS_ITEM.with(|c| c.borrow().as_ref().and_then(|item| {
        let mtm = MainThreadMarker::new()?;
        let btn = item.button(mtm)?;
        let w = btn.window()?;
        Some(unsafe { w.frame() })
    })) else {
        return;
    };
    eprintln!("[spike] status button frame: {f:?}");
    BUTTON_FRAME.with(|c| *c.borrow_mut() = Some(f));
}

/// 热键触发(AppKit 侧 toggle 面板);带日志定位断点
fn toggle_panel() {
    let Some(p) = find_gpui_panel() else {
        eprintln!("[spike] toggle: 未找到 GPUIPanel 窗口");
        return;
    };
    unsafe {
        let vis = p.isVisible();
        eprintln!("[spike] toggle: 找到面板 visible={vis}");
        if vis {
            let _: () = msg_send![&p, orderOut: std::ptr::null::<objc2::runtime::AnyObject>()];
        } else {
            // 每次显示都重新锚定到状态栏按钮正下方
            let anchor = BUTTON_FRAME.with(|c| *c.borrow());
            if let Some(bf) = anchor {
                let (w, h) = (400.0f64, 500.0f64);
                let x = bf.origin.x + bf.size.width / 2.0 - w / 2.0;
                let y = bf.origin.y - h - 8.0;
                p.setFrame_display(
                    objc2_foundation::NSRect::new(
                        objc2_foundation::NSPoint::new(x, y),
                        objc2_foundation::NSSize::new(w, h),
                    ),
                    true,
                );
            }
            let _: () = msg_send![&p, makeKeyAndOrderFront: std::ptr::null::<objc2::runtime::AnyObject>()];
        }
    }
}

type EventHandlerCallRef = *mut std::ffi::c_void;
type EventRef = *mut std::ffi::c_void;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn InstallEventHandler(
        target: *mut std::ffi::c_void,
        handler: unsafe extern "C" fn(EventHandlerCallRef, EventRef, *mut std::ffi::c_void) -> i32,
        num_types: usize,
        types: *const EventTypeSpec,
        user_data: *mut std::ffi::c_void,
        out: *mut *mut std::ffi::c_void,
    ) -> i32;
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

const K_EVENT_CLASS_KEYBOARD: u32 = 0x6b657963; // 'keyc'
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;

unsafe extern "C" fn hotkey_handler(
    _call: EventHandlerCallRef,
    _event: EventRef,
    _user: *mut std::ffi::c_void,
) -> i32 {
    eprintln!("[spike] hotkey_handler 触发");
    toggle_panel();
    0
}

/// 真实注册 Option+V(GPUI 初始化之后的时序——迁移后主项目将采用的时序)
fn register_hotkey_and_handler() {
    unsafe {
        let mut handler: *mut std::ffi::c_void = std::ptr::null_mut();
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let ist = InstallEventHandler(
            carbon::GetApplicationEventTarget(),
            hotkey_handler,
            1,
            &spec,
            std::ptr::null_mut(),
            &mut handler,
        );
        eprintln!("[spike] InstallEventHandler: {ist}");

        let mut hk: *mut std::ffi::c_void = std::ptr::null_mut();
        let st = carbon::RegisterEventHotKey(
            9, // V
            carbon::OPTION_KEY,
            carbon::EventHotKeyID { signature: 0x53504b53, id: 1 },
            carbon::GetApplicationEventTarget(),
            0,
            &mut hk,
        );
        eprintln!("[spike] RegisterEventHotKey: {st}");
    }
}

// ---------------- AppKit 接缝 ----------------

fn find_gpui_panel() -> Option<Retained<NSPanel>> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(mtm);
    for window in app.windows().iter() {
        let class_name = window.className().to_string();
        if class_name == "GPUIPanel" {
            let panel: *mut NSPanel = Retained::into_raw(window) as *mut NSPanel;
            return Some(unsafe { Retained::from_raw(panel) }?);
        }
    }
    None
}

fn set_activation_policy_accessory() {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    println!("[spike] activation policy → Accessory");
}

/// gpui 的 Blurred 背景用 BlurredView(NSVisualEffectView 子类)硬编码
/// Selection 材质(很淡);换成 HUDWindow(浓深色,与现有 AppKit 面板一致)
fn retune_blur_material() {
    use objc2_app_kit::{NSVisualEffectMaterial, NSVisualEffectView};
    let Some(panel) = find_gpui_panel() else {
        eprintln!("[spike] retune: 未找到面板");
        return;
    };
    unsafe fn apply(view: &objc2_app_kit::NSView) {
        if view.className().to_string() == "BlurredView" {
            let v = (view as *const objc2_app_kit::NSView) as *const NSVisualEffectView;
            NSVisualEffectView::setMaterial(&*v, NSVisualEffectMaterial::HUDWindow);
            eprintln!("[spike] retune: BlurredView → HUDWindow 材质");
            return;
        }
        for sub in view.subviews().iter() {
            apply(&sub);
        }
    }
    unsafe {
        apply(&panel.contentView().expect("contentView"));
    }
}

// ---------------- Status item ----------------

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SpikeController"]
    pub struct SpikeController;

    impl SpikeController {
        #[unsafe(method(togglePanel:))]
        unsafe fn toggle_panel(&self, _sender: *mut NSObject) {
            toggle_panel();
        }
    }
);

fn create_status_item(mtm: MainThreadMarker) -> Retained<NSStatusItem> {
    let controller: Retained<SpikeController> =
        unsafe { msg_send![SpikeController::alloc(mtm), init] };
    unsafe {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(-2.0);
        let button = item.button(mtm).expect("button");
        let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("clipboard"),
            None,
        );
        if let Some(icon) = icon {
            button.setImage(Some(&icon));
        } else {
            button.setTitle(&NSString::from_str("S"));
        }
        button.setTarget(Some(&controller));
        button.setAction(Some(objc2::sel!(togglePanel:)));
        // NSButton 的 target 是 unsafe unretained,controller 必须永久保活
        std::mem::forget(controller);
        item
    }
}

// ---------------- GPUI 内容 ----------------

use gpui::{
    actions, div, prelude::*, px, rgb, App, Application, Bounds, Context, KeyBinding,
    SharedString, Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions,
};

actions!(spike, [Quit]);

struct PanelUi {
    items: Vec<SharedString>,
}

impl Render for PanelUi {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self
            .items
            .iter()
            .enumerate()
            .map(|(i, text)| {
                div()
                    .flex()
                    .flex_col()
                    .px_4()
                    .py_2()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(rgb(0xffffff))
                            .child(text.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(rgb(0x999999))
                            .child(format!("文本 · 第 {} 行", i + 1)),
                    )
            })
            .collect::<Vec<_>>();

        div()
            .flex()
            .flex_col()
            .size_full()
            .rounded_lg()
            .overflow_hidden()
            // 深色底:压住模糊层的透度(90% 不透明,保留一点玻璃感)
            .bg(gpui::rgba(0x1c1c1ee6))
            // 假搜索框
            .child(
                div()
                    .mx_3()
                    .mt_3()
                    .p_2()
                    .rounded_md()
                    .bg(rgb(0x3a3a3c))
                    .text_size(px(13.0))
                    .text_color(rgb(0x999999))
                    .child("搜索剪贴板历史"),
            )
            .child(div().flex().flex_col().gap_1().mt_2().children(rows))
    }
}

// ---------------- main ----------------

fn main() {
    // 注意:任何 AppKit 调用都必须在 gpui run 闭包内(提前调 sharedApplication
    // 会创建原生 NSApplication,导致 gpui 的 GPUIApplication ivar 挂载失败)
    Application::new().run(|cx: &mut App| {
        // Cmd+Q 退出(spike 没有应用菜单,需手动绑定)
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.on_action(|_: &Quit, cx| cx.quit());

        // 所有 AppKit 都必须在 gpui run 闭包内(GPUIApplication 已是 shared 实例)
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        let status_item = create_status_item(mtm);
        set_status_item(status_item);

        // 状态栏布局完成后取按钮真实 frame(1 秒延迟)
        let frame_block = block2::RcBlock::new(|_t: std::ptr::NonNull<objc2_foundation::NSTimer>| {
            remember_button_frame();
        });
        let t = unsafe {
            objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                1.0, false, &frame_block,
            )
        };
        std::mem::forget(t);

        // 热键注册放在 GPUI 初始化之后(迁移后主项目将采用的时序)
        register_hotkey_and_handler();

        set_activation_policy_accessory();

        // GPUI PopUp 面板:初始位置也锚定状态栏按钮下方(取不到用缺省)
        let anchor = BUTTON_FRAME.with(|c| *c.borrow()).unwrap_or(
            objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(800.0, 800.0),
                objc2_foundation::NSSize::new(400.0, 300.0),
            ),
        );
        let (w, h) = (400.0f32, 500.0f32);
        let bounds = Bounds {
            origin: gpui::point(
                px((anchor.origin.x + anchor.size.width / 2.0) as f32 - w / 2.0),
                px((anchor.origin.y) as f32 - h - 8.0),
            ),
            size: gpui::size(px(w), px(h)),
        };

        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: None,
                focus: false,
                show: true,
                kind: WindowKind::PopUp,
                is_movable: false,
                window_background: WindowBackgroundAppearance::Blurred,
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| PanelUi {
                    items: (0..20)
                        .map(|i| SharedString::from(format!("剪贴板条目 {i} — 示例内容 {i}")))
                        .collect(),
                })
            },
        )
        .expect("open window");

        retune_blur_material();

        println!("[spike] GPUI PopUp 窗口已打开;按 Option+V 或点图标 toggle");
        // GPUI run 不退出(spike 不处理退出;直接 kill 进程)
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        std::mem::forget(app);
    });
}
