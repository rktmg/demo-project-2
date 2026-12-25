// SPDX-License-Identifier: GPL-3.0-only
//! The classes Android and libXlorie expect to find, as data.
//!
//! `xtask` writes them into `classes.dex`; `droiddesk-android` registers its functions for the
//! methods marked [`Body::Native`] and refuses to start if one is missing. Nothing here holds
//! logic: every method is native, returns a constant, or forwards a constructor.
#![no_std]
#![forbid(unsafe_code)]

pub const ACTIVITY: &str = "android/app/Activity";
pub const SERVICE: &str = "android/app/Service";
pub const SURFACE_VIEW: &str = "android/view/SurfaceView";
pub const INPUT_CONNECTION: &str = "android/view/inputmethod/BaseInputConnection";

pub const TASK: &str = "com/orailnoor/droiddesk/DdTask";
pub const VIEW: &str = "com/orailnoor/droiddesk/DdView";
pub const INPUT: &str = "com/orailnoor/droiddesk/DdInputConnection";
pub const NODES: &str = "com/orailnoor/droiddesk/DdNodeProvider";
pub const MAIN: &str = "com/orailnoor/droiddesk/MainActivity";
pub const DESKTOP: &str = "com/orailnoor/droiddesk/DesktopActivity";
pub const KEEP_ALIVE: &str = "com/orailnoor/droiddesk/DroidDeskService";
pub const X11_SERVICE: &str = "com/orailnoor/droiddesk/X11ServerService";
pub const LORIE_MAIN: &str = "com/termux/x11/MainActivity";
pub const LORIE_VIEW: &str = "com/termux/x11/LorieView";
pub const CMD_ENTRY: &str = "com/termux/x11/CmdEntryPoint";

/// Value of `DdView.kind`.
pub const KIND_APP: i32 = 0;
pub const KIND_X11: i32 = 1;
pub const KIND_OVERLAY: i32 = 2;

pub const PUBLIC: u32 = 0x1;
pub const PROTECTED: u32 = 0x4;
pub const STATIC: u32 = 0x8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// Implemented in `droiddesk-android`.
    Native,
    /// Implemented and registered by libXlorie.so.
    Xlorie,
    /// Returns nothing, `null`, 0 or false.
    Zero,
    /// Constructor that passes its arguments, then the constant if any, to the superclass and
    /// stores its last argument in the class's own field when it has one more than the parent.
    Construct(Super),
    /// Returns the class's static `instance` field.
    Instance,
}

/// How a constructor calls the superclass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Super {
    /// `super()`; the only argument goes into the field.
    Nothing,
    /// `super(first)`; the second argument, if present, goes into the field.
    First,
    /// `super(first, constant)`.
    FirstAnd(i32),
    /// `super(first, second)`; both are passed on.
    Both,
}

pub struct Method {
    pub name: &'static str,
    pub sig: &'static str,
    pub access: u32,
    pub body: Body,
}

pub struct Class {
    pub name: &'static str,
    pub parent: &'static str,
    pub interfaces: &'static [&'static str],
    /// Public instance field (name, type descriptor).
    pub field: Option<(&'static str, &'static str)>,
    /// Library loaded by the static initialiser.
    pub library: Option<&'static str>,
    /// Has a static `instance` of itself, made by the static initialiser.
    pub singleton: bool,
    pub methods: &'static [Method],
}

const fn native(name: &'static str, sig: &'static str) -> Method {
    Method {
        name,
        sig,
        access: PUBLIC,
        body: Body::Native,
    }
}
const fn hook(name: &'static str, sig: &'static str) -> Method {
    Method {
        name,
        sig,
        access: PROTECTED,
        body: Body::Native,
    }
}
const fn xlorie(name: &'static str, sig: &'static str) -> Method {
    Method {
        name,
        sig,
        access: PUBLIC,
        body: Body::Xlorie,
    }
}
const fn xlorie_static(name: &'static str, sig: &'static str) -> Method {
    Method {
        name,
        sig,
        access: PUBLIC | STATIC,
        body: Body::Xlorie,
    }
}
const fn zero(name: &'static str, sig: &'static str) -> Method {
    Method {
        name,
        sig,
        access: PUBLIC,
        body: Body::Zero,
    }
}
const fn new(sig: &'static str, how: Super) -> Method {
    Method {
        name: "<init>",
        sig,
        access: PUBLIC,
        body: Body::Construct(how),
    }
}

const OWN: Option<&str> = Some("droiddesk");
const XLORIE: Option<&str> = Some("Xlorie");

pub const CLASSES: &[Class] = &[
    Class {
        name: TASK,
        parent: "java/lang/Object",
        interfaces: &["java/lang/Runnable"],
        field: Some(("id", "J")),
        library: OWN,
        singleton: false,
        methods: &[new("(J)V", Super::Nothing), native("run", "()V")],
    },
    Class {
        name: VIEW,
        parent: SURFACE_VIEW,
        interfaces: &[
            "android/view/SurfaceHolder$Callback",
            "android/content/ClipboardManager$OnPrimaryClipChangedListener",
        ],
        field: Some(("kind", "I")),
        library: OWN,
        singleton: false,
        methods: &[
            new("(Landroid/content/Context;I)V", Super::First),
            native("surfaceCreated", "(Landroid/view/SurfaceHolder;)V"),
            native("surfaceChanged", "(Landroid/view/SurfaceHolder;III)V"),
            native("surfaceDestroyed", "(Landroid/view/SurfaceHolder;)V"),
            native("onTouchEvent", "(Landroid/view/MotionEvent;)Z"),
            native("onGenericMotionEvent", "(Landroid/view/MotionEvent;)Z"),
            native("dispatchKeyEventPreIme", "(Landroid/view/KeyEvent;)Z"),
            native("onKeyDown", "(ILandroid/view/KeyEvent;)Z"),
            native("onKeyUp", "(ILandroid/view/KeyEvent;)Z"),
            native("onCheckIsTextEditor", "()Z"),
            native(
                "onCreateInputConnection",
                "(Landroid/view/inputmethod/EditorInfo;)Landroid/view/inputmethod/InputConnection;",
            ),
            native(
                "onApplyWindowInsets",
                "(Landroid/view/WindowInsets;)Landroid/view/WindowInsets;",
            ),
            native("onPrimaryClipChanged", "()V"),
            native("onHoverEvent", "(Landroid/view/MotionEvent;)Z"),
            native(
                "getAccessibilityNodeProvider",
                "()Landroid/view/accessibility/AccessibilityNodeProvider;",
            ),
            // Looked up by libXlorie on LorieView, which inherits them.
            native("resetIme", "()V"),
            native("setClipboardText", "(Ljava/lang/String;)V"),
            native("requestClipboard", "()V"),
        ],
    },
    Class {
        name: INPUT,
        parent: INPUT_CONNECTION,
        interfaces: &[],
        field: Some(("kind", "I")),
        library: OWN,
        singleton: false,
        methods: &[
            new("(Landroid/view/View;Z)V", Super::Both),
            // X11 windows cannot be inspected, so there is never any editable text.
            zero("getEditable", "()Landroid/text/Editable;"),
            native("beginBatchEdit", "()Z"),
            native("endBatchEdit", "()Z"),
            native("getTextBeforeCursor", "(II)Ljava/lang/CharSequence;"),
            native("getTextAfterCursor", "(II)Ljava/lang/CharSequence;"),
            native("setComposingRegion", "(II)Z"),
            native("setComposingText", "(Ljava/lang/CharSequence;I)Z"),
            native("commitText", "(Ljava/lang/CharSequence;I)Z"),
            native("finishComposingText", "()Z"),
            native("deleteSurroundingText", "(II)Z"),
            native("deleteSurroundingTextInCodePoints", "(II)Z"),
            native("setSelection", "(II)Z"),
            native("performEditorAction", "(I)Z"),
            native("sendKeyEvent", "(Landroid/view/KeyEvent;)Z"),
        ],
    },
    Class {
        name: NODES,
        parent: "android/view/accessibility/AccessibilityNodeProvider",
        interfaces: &[],
        field: Some(("kind", "I")),
        library: OWN,
        singleton: false,
        methods: &[
            new("(I)V", Super::Nothing),
            native(
                "createAccessibilityNodeInfo",
                "(I)Landroid/view/accessibility/AccessibilityNodeInfo;",
            ),
            native(
                "findFocus",
                "(I)Landroid/view/accessibility/AccessibilityNodeInfo;",
            ),
            native("performAction", "(IILandroid/os/Bundle;)Z"),
        ],
    },
    Class {
        name: MAIN,
        parent: ACTIVITY,
        interfaces: &[],
        field: None,
        library: OWN,
        singleton: false,
        methods: &[
            new("()V", Super::Nothing),
            hook("onCreate", "(Landroid/os/Bundle;)V"),
            hook("onNewIntent", "(Landroid/content/Intent;)V"),
            hook("onResume", "()V"),
            hook("onDestroy", "()V"),
            native(
                "onConfigurationChanged",
                "(Landroid/content/res/Configuration;)V",
            ),
            native("onBackPressed", "()V"),
        ],
    },
    Class {
        name: DESKTOP,
        parent: ACTIVITY,
        interfaces: &[],
        field: None,
        library: OWN,
        singleton: false,
        methods: &[
            new("()V", Super::Nothing),
            hook("onCreate", "(Landroid/os/Bundle;)V"),
            hook("onResume", "()V"),
            hook("onPause", "()V"),
            hook("onDestroy", "()V"),
            native(
                "onConfigurationChanged",
                "(Landroid/content/res/Configuration;)V",
            ),
            native("onWindowFocusChanged", "(Z)V"),
        ],
    },
    Class {
        name: KEEP_ALIVE,
        parent: SERVICE,
        interfaces: &[],
        field: None,
        library: OWN,
        singleton: false,
        methods: &[
            new("()V", Super::Nothing),
            native("onCreate", "()V"),
            native("onStartCommand", "(Landroid/content/Intent;II)I"),
            native("onDestroy", "()V"),
            zero("onBind", "(Landroid/content/Intent;)Landroid/os/IBinder;"),
        ],
    },
    Class {
        name: X11_SERVICE,
        parent: SERVICE,
        interfaces: &[],
        field: None,
        library: OWN,
        singleton: false,
        methods: &[
            new("()V", Super::Nothing),
            native("onCreate", "()V"),
            native("onStartCommand", "(Landroid/content/Intent;II)I"),
            native("onDestroy", "()V"),
            zero("onBind", "(Landroid/content/Intent;)Landroid/os/IBinder;"),
        ],
    },
    // ── Names compiled into libXlorie.so ──
    Class {
        name: LORIE_MAIN,
        parent: "java/lang/Object",
        interfaces: &[],
        field: None,
        library: OWN,
        singleton: true,
        methods: &[
            new("()V", Super::Nothing),
            Method {
                name: "getInstance",
                sig: "()Lcom/termux/x11/MainActivity;",
                access: PUBLIC | STATIC,
                body: Body::Instance,
            },
            native("clientConnectedStateChanged", "()V"),
        ],
    },
    Class {
        name: LORIE_VIEW,
        parent: VIEW,
        interfaces: &[],
        field: None,
        library: XLORIE,
        singleton: false,
        methods: &[
            new("(Landroid/content/Context;)V", Super::FirstAnd(KIND_X11)),
            // Reports the visible part when zoomed; DroidDesk always shows the whole desktop.
            Method {
                name: "setRendererViewport",
                sig: "(IIIIFFFF)V",
                access: PUBLIC | STATIC,
                body: Body::Zero,
            },
            xlorie("nativeInit", "()V"),
            xlorie("surfaceChanged", "(Landroid/view/Surface;)V"),
            xlorie_static("setViewport", "(IIIIII)V"),
            xlorie_static("setRendererZoom", "(I)V"),
            xlorie("setFiltering", "(I)V"),
            xlorie_static("connect", "(I)V"),
            xlorie_static("connected", "()Z"),
            xlorie_static("startLogcat", "(I)V"),
            xlorie_static("setClipboardSyncEnabled", "(ZZ)V"),
            xlorie("sendClipboardAnnounce", "()V"),
            xlorie("sendClipboardEvent", "([B)V"),
            xlorie_static("sendWindowChange", "(IIILjava/lang/String;)V"),
            xlorie("sendMouseEvent", "(FFIZZ)V"),
            xlorie("sendTouchEvent", "(IIII)V"),
            xlorie("sendStylusEvent", "(FFIIIIIZZ)V"),
            xlorie_static("requestStylusEnabled", "(Z)V"),
            xlorie("sendKeyEvent", "(IIZI)Z"),
            xlorie("sendTextEvent", "([B)V"),
            xlorie_static("requestConnection", "()Z"),
        ],
    },
    Class {
        name: CMD_ENTRY,
        parent: "java/lang/Object",
        interfaces: &[],
        field: None,
        library: XLORIE,
        singleton: false,
        methods: &[
            new("()V", Super::Nothing),
            xlorie_static("start", "([Ljava/lang/String;)Z"),
            xlorie("getXConnection", "()Landroid/os/ParcelFileDescriptor;"),
            xlorie("getLogcatOutput", "()Landroid/os/ParcelFileDescriptor;"),
        ],
    },
];
