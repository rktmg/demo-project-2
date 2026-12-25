// SPDX-License-Identifier: GPL-3.0-only
//! The app as a screen reader sees it: every control has a name, a role and a state, and can be
//! used without looking.
mod common;

use common::Rig;
use droiddesk_core::DesktopEnv;
use droiddesk_linux::snapshot::SnapshotInfo;
use droiddesk_package_manager::{Package, Upgrade};
use droiddesk_runtime::model::{SessionState, Task, Tone};
use egui::accesskit::{Action, ActionRequest, Live, Node, NodeId, Role, Toggled, TreeId};

const CONTROLS: [Role; 6] = [
    Role::Button,
    Role::CheckBox,
    Role::RadioButton,
    Role::Tab,
    Role::Switch,
    Role::TextInput,
];

fn new() -> Rig {
    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    {
        let mut m = rig.engine.model();
        m.gpu = "Adreno (Snapdragon)";
        m.renderer = "Turnip + Zink";
    }
    rig.settle();
    rig
}

/// What AccessKit passes to Android: the value of plain text, the label of everything else.
fn label(n: &Node) -> String {
    if n.role() == Role::Label {
        n.value()
    } else {
        n.label()
    }
    .unwrap_or_default()
    .to_owned()
}

fn find(rig: &Rig, name: &str) -> (NodeId, Node) {
    let all = || {
        rig.spoken
            .iter()
            .map(|(_, n)| format!("{:?} {:?}", n.role(), label(n)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    rig.spoken
        .iter()
        .find(|(_, n)| label(n) == name)
        .unwrap_or_else(|| panic!("nothing is called {name:?}:\n{}", all()))
        .clone()
}

/// Double tap in TalkBack.
fn activate(rig: &mut Rig, name: &str) {
    let (id, node) = find(rig, name);
    assert!(node.supports_action(Action::Click), "{name}");
    rig.frame(vec![egui::Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: id,
        data: None,
    })]);
    rig.settle();
}

/// Rules for every screen.
fn check(rig: &Rig, screen: &str) {
    assert!(rig.spoken.len() > 3, "{screen}: {:?}", rig.spoken);
    let mut names = vec![];
    for (_, n) in &rig.spoken {
        let text = label(n);
        assert!(
            !text.chars().any(|c| ('\u{e000}'..='\u{f8ff}').contains(&c)),
            "{screen}: an icon would be spoken: {n:?}"
        );
        if matches!(n.role(), Role::Label | Role::Heading | Role::Image) {
            assert!(!text.trim().is_empty(), "{screen}: something silent: {n:?}");
        }
        if CONTROLS.contains(&n.role()) || n.supports_action(Action::Click) {
            assert!(
                !text.trim().is_empty(),
                "{screen}: a control without a name: {n:?}"
            );
            assert!(n.bounds().is_some(), "{screen}: {text} has no place");
            if n.role() == Role::Button {
                assert!(
                    !names.contains(&text),
                    "{screen}: two buttons are called {text:?}"
                );
                names.push(text);
            }
        }
    }
    assert!(
        rig.spoken.iter().any(|(_, n)| n.role() == Role::Heading),
        "{screen} has no heading"
    );
}

fn installed(rig: &mut Rig) {
    {
        let mut m = rig.engine.model();
        m.desktop = Some(DesktopEnv::Xfce4);
        m.android_apps = droiddesk_runtime::Platform::android_apps(&*rig.phone);
        m.snapshots = [1_798_107_300, 1_798_207_300]
            .map(|t| SnapshotInfo {
                name: format!("s{t}.zip"),
                size: 1 << 20,
                created: t,
            })
            .into();
        m.store.upgrades = vec![Upgrade {
            name: "htop".into(),
            installed: "3.3".into(),
            available: "3.4".into(),
        }];
        m.store.upgrades_checked = true;
    }
    rig.settle();
}

#[test]
fn every_screen_follows_the_rules() {
    let mut rig = new();
    check(&rig, "welcome");
    // One of the four desktops is chosen, and that is spoken.
    let (_, first) = find(&rig, "XFCE, Light and fast, made for touch. Recommended");
    assert_eq!(
        (first.role(), first.toggled()),
        (Role::RadioButton, Some(Toggled::True))
    );
    {
        let mut t = Task::new("Installing xfwm4...");
        t.fraction = 0.46;
        rig.engine.model().setup = Some(t);
    }
    rig.settle();
    check(&rig, "installing");
    let (_, bar) = find(&rig, "Progress");
    assert_eq!(
        (bar.role(), bar.numeric_value(), bar.max_numeric_value()),
        (Role::ProgressIndicator, Some(46.0), Some(100.0))
    );
    assert_eq!(
        find(&rig, "Installing xfwm4...").1.live(),
        Some(Live::Polite),
        "progress is announced"
    );
    rig.engine.model().setup_error = Some("No space left".into());
    rig.settle();
    check(&rig, "failed");
    rig.engine.model().setup = None;
    rig.engine.model().setup_error = None;
    rig.engine.model().setup_done = true;
    rig.settle();
    check(&rig, "ready");

    let mut rig = new();
    installed(&mut rig);
    rig.engine.model().session = SessionState::Running;
    rig.settle();
    check(&rig, "home");
    for page in [
        "Search, dock and backups, Find programs and files, save your work",
        "Storage, Space used by Ubuntu and clean-up",
    ] {
        activate(&mut rig, page);
        rig.wait("measured", |r| !r.engine.model().measuring_storage);
        rig.settle();
        check(&rig, page);
        activate(&mut rig, "Back");
    }
    activate(&mut rig, "Settings");
    check(&rig, "settings");
    activate(&mut rig, "Terminal");
    check(&rig, "terminal");
    assert_eq!(find(&rig, "Command").1.role(), Role::TextInput);
    activate(&mut rig, "Apps");
    check(&rig, "store");
    activate(&mut rig, "Updates (1)");
    check(&rig, "updates");
    activate(&mut rig, "Installed");
    std::thread::sleep(std::time::Duration::from_millis(300));
    rig.engine.model().store.installed = ["gimp", "vlc"]
        .map(|n| Package {
            name: n.into(),
            version: "3.0".into(),
            section: "graphics".into(),
            installed: true,
            gui: true,
            ..Default::default()
        })
        .into();
    rig.settle();
    check(&rig, "installed");
    activate(&mut rig, "Remove GIMP");
    check(&rig, "question");
    let (_, dialog) = find(&rig, "Remove GIMP?");
    assert_eq!(dialog.role(), Role::Heading);
}

#[test]
fn states_are_spoken_and_can_be_changed() {
    let mut rig = new();
    installed(&mut rig);
    assert_eq!(find(&rig, "Home").1.is_selected(), Some(true));
    activate(&mut rig, "Settings");
    assert_eq!(find(&rig, "Home").1.is_selected(), Some(false));
    let auto = "Open automatically, Start the desktop when DroidDesk opens";
    let (_, n) = find(&rig, auto);
    assert_eq!(
        (n.role(), n.toggled()),
        (Role::Switch, Some(Toggled::False))
    );
    activate(&mut rig, auto);
    assert_eq!(find(&rig, auto).1.toggled(), Some(Toggled::True));
    assert!(rig.engine.settings().auto_start_desktop);
    let (_, n) = find(&rig, "150%");
    assert_eq!(
        (n.role(), n.toggled()),
        (Role::RadioButton, Some(Toggled::True))
    );
    activate(&mut rig, "200%");
    assert_eq!(rig.engine.settings().display_scale, 200);
    rig.swipe_up(700.0);
    activate(&mut rig, "Advanced");
    // Information is not a button.
    let info = rig
        .spoken
        .iter()
        .find(|(_, n)| label(n).starts_with("System, Android"))
        .unwrap();
    assert!(!info.1.supports_action(Action::Click));
}

#[test]
fn messages_are_announced() {
    let mut rig = new();
    installed(&mut rig);
    rig.engine
        .notify(Tone::Error, "The desktop could not start");
    rig.settle();
    let (_, n) = find(&rig, "The desktop could not start");
    assert_eq!(n.live(), Some(Live::Polite));
}

#[test]
fn text_can_be_entered() {
    let mut rig = new();
    installed(&mut rig);
    activate(&mut rig, "Apps");
    activate(&mut rig, "Search all packages");
    rig.frame(vec![egui::Event::Text("gimp".into())]);
    rig.settle();
    let (_, field) = find(&rig, "Search all packages");
    assert_eq!(field.role(), Role::TextInput);
    assert_eq!(
        field.value(),
        Some("gimp"),
        "the content is separate from the name"
    );
}

#[test]
fn lists_can_be_paged_and_follow_the_reader() {
    let mut rig = new();
    installed(&mut rig);
    activate(&mut rig, "Settings");
    let view = |rig: &Rig| {
        rig.spoken
            .iter()
            .find(|(_, n)| n.role() == Role::ScrollView)
            .unwrap()
            .clone()
    };
    let (id, n) = view(&rig);
    assert!(n.supports_action(Action::ScrollDown) && !n.supports_action(Action::ScrollUp));
    assert!(n.scroll_y_max().unwrap() > 100.0);
    let ask = |rig: &mut Rig, action, target_node| {
        rig.frame(vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })]);
        rig.settle();
    };
    ask(&mut rig, Action::ScrollDown, id);
    let (_, n) = view(&rig);
    let page = n.scroll_y().unwrap();
    assert!(
        page > 200.0 || page == n.scroll_y_max().unwrap(),
        "{page} of {:?}",
        n.scroll_y_max()
    );
    assert!(n.supports_action(Action::ScrollUp));
    ask(&mut rig, Action::ScrollUp, id);
    assert_eq!(view(&rig).1.scroll_y(), Some(0.0));

    // Moving to an entry below the edge brings it into view.
    let snapshot = |rig: &Rig| {
        droiddesk_ui::access::Snapshot::new(&egui::accesskit::TreeUpdate {
            nodes: rig.spoken.clone(),
            tree: None,
            tree_id: TreeId::ROOT,
            focus: rig.spoken[0].0,
        })
    };
    let last = "About and licenses, GPL-3.0, credits, notices";
    let (target, _) = find(&rig, last);
    assert!(
        snapshot(&rig).reveal(find(&rig, "Light").0).is_none(),
        "already visible"
    );
    let request = snapshot(&rig).reveal(target).expect("out of view");
    rig.frame(vec![egui::Event::AccessKitActionRequest(request)]);
    rig.settle();
    assert!(
        snapshot(&rig).reveal(target).is_none(),
        "{:?}",
        find(&rig, last)
    );
    activate(&mut rig, last);
    check(&rig, "about");
}
