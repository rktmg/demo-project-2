// SPDX-License-Identifier: GPL-3.0-only
//! Search, dock and snapshots.
use super::scroll;
use crate::app::{Actions, App, Confirm};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_config::MAX_DOCK_APPS;
use droiddesk_core::text::format_bytes;
use droiddesk_runtime::icons::Icon;
use droiddesk_runtime::search::Target;
use droiddesk_runtime::Model;
use egui::{RichText, Ui};
use egui_phosphor::regular as icon;

fn android_icon(app: &mut App, ui: &Ui, package: &str) -> Option<egui::TextureId> {
    let platform = app.engine.platform().clone();
    // An app without an icon gets an empty PNG, which is remembered as "no icon".
    app.images.get(ui.ctx(), &format!("android:{package}"), || {
        Some(Icon::Png(
            platform.app_icon_png(package).unwrap_or_default(),
        ))
    })
}

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if widgets::text_field(
        ui,
        p,
        &mut app.search,
        "Search apps, folders and settings",
        false,
    )
    .changed()
    {
        let query = app.search.clone();
        actions.push(Box::new(move |a| {
            a.search_results = a.engine.search_everything(&query)
        }));
    }
    scroll(ui, "tools", |ui| {
        if app.search.trim().is_empty() {
            dock(app, ui, p, m, actions);
            snapshots(ui, p, m, actions);
        } else {
            results(app, ui, p, actions);
        }
    });
}

fn results(app: &mut App, ui: &mut Ui, p: &Palette, actions: &mut Actions) {
    if app.search_results.is_empty() {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("Nothing found").color(p.muted)));
        return;
    }
    let items = app.search_results.clone();
    widgets::list(ui, p, |ui| {
        for item in items {
            let (glyph, color) = match &item.target {
                Target::Android(_) => (icon::ANDROID_LOGO, SUCCESS),
                Target::Linux(_) => (icon::LINUX_LOGO, WARNING),
                Target::Folder(_) => (icon::FOLDER, PRIMARY),
                Target::Setting(_) => (icon::GEAR, p.muted),
            };
            let image = if let Target::Android(package) = &item.target {
                android_icon(app, ui, package)
            } else {
                None
            };
            let lead = image.map_or(Lead::Icon(glyph, color), Lead::Image);
            if widgets::row(ui, p, lead, &item.label, &item.subtitle, Trail::Chevron).clicked() {
                let target = item.target.clone();
                actions.push(Box::new(move |a| a.engine.launch_item(target)));
            }
        }
    });
}

fn dock(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let settings = app.engine.settings();
    // Not `engine.dock_packages()`: that would lock the model we are holding.
    let pinned: Vec<String> = settings.dock_packages.unwrap_or_else(|| {
        m.android_apps
            .iter()
            .filter(|a| a.package == "com.android.chrome")
            .map(|a| a.package.clone())
            .collect()
    });
    widgets::section(
        ui,
        p,
        &format!("Dock · {} of {MAX_DOCK_APPS} Android apps", pinned.len()),
    );
    widgets::list(ui, p, |ui| {
        if pinned.is_empty() {
            widgets::row(
                ui,
                p,
                Lead::Icon(icon::PUSH_PIN, p.muted),
                "No apps pinned",
                "Android apps you add open from the Linux dock",
                Trail::None,
            );
        }
        for package in &pinned {
            let label = m
                .android_apps
                .iter()
                .find(|a| a.package == *package)
                .map_or(package.as_str(), |a| a.label.as_str())
                .to_owned();
            let lead = android_icon(app, ui, package)
                .map_or(Lead::Icon(icon::ANDROID_LOGO, SUCCESS), Lead::Image);
            if widgets::row(
                ui,
                p,
                lead,
                &label,
                "Tap to remove from the dock",
                Trail::Value(icon::MINUS_CIRCLE),
            )
            .clicked()
            {
                let next: Vec<String> = pinned.iter().filter(|x| *x != package).cloned().collect();
                actions.push(Box::new(move |a| a.engine.set_dock(next)));
            }
        }
        if pinned.len() < MAX_DOCK_APPS {
            let trail = if app.adding_to_dock {
                Trail::Value("Close")
            } else {
                Trail::Chevron
            };
            if widgets::row(
                ui,
                p,
                Lead::Icon(icon::PLUS, PRIMARY),
                "Add an Android app",
                "",
                trail,
            )
            .clicked()
            {
                app.adding_to_dock = !app.adding_to_dock;
            }
        }
    });
    if !app.adding_to_dock || pinned.len() >= MAX_DOCK_APPS {
        return;
    }
    ui.add_space(4.0);
    widgets::text_field(ui, p, &mut app.dock_search, "Search installed apps", false);
    let needle = app.dock_search.to_lowercase();
    widgets::list(ui, p, |ui| {
        let free: Vec<_> = m
            .android_apps
            .iter()
            .filter(|a| !pinned.contains(&a.package) && a.label.to_lowercase().contains(&needle))
            .collect();
        if free.is_empty() {
            widgets::row(
                ui,
                p,
                Lead::Icon(icon::MAGNIFYING_GLASS, p.muted),
                "No matching apps",
                "",
                Trail::None,
            );
        }
        for a in free {
            let lead = android_icon(app, ui, &a.package)
                .map_or(Lead::Icon(icon::ANDROID_LOGO, SUCCESS), Lead::Image);
            if widgets::row(ui, p, lead, &a.label, "", Trail::Value(icon::PLUS_CIRCLE)).clicked() {
                let mut next = pinned.clone();
                next.push(a.package.clone());
                actions.push(Box::new(move |app| app.engine.set_dock(next)));
            }
        }
    });
}

fn snapshots(ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    widgets::section(ui, p, "Backups");
    widgets::card(ui, p, |ui| {
        ui.label(RichText::new("Desktop snapshot").size(17.0));
        widgets::wrapped(
            ui,
            RichText::new("Your Linux files, desktop settings and the list of installed packages.")
                .size(14.0)
                .color(p.muted),
        );
        if let Some(status) = &m.snapshot_busy {
            ui.horizontal(|ui| {
                widgets::spinner(ui, 22.0, PRIMARY, p.raised);
                ui.label(RichText::new(status).color(p.muted));
            });
        } else if widgets::button(ui, p, "Create snapshot", Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| a.engine.create_snapshot()));
        }
    });
    for (name, stamp) in &m.kept_homes {
        ui.add_space(2.0);
        widgets::card(ui, p, |ui| {
            let date = droiddesk_runtime::storage::display_stamp(stamp);
            ui.label(RichText::new("Files from before a restore").size(16.0));
            ui.label(
                RichText::new(format!("Replaced on {date}"))
                    .size(13.5)
                    .color(p.muted),
            );
            ui.horizontal(|ui| {
                let idle = m.snapshot_busy.is_none();
                let kept = name.clone();
                if widgets::pill(ui, "Put back", &format!("Put back the files of {date}"), PRIMARY, idle).clicked() {
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Use these files again?".into(),
                            body: "The Linux session will stop. The files in use now are kept too, and appear in this list.".into(),
                            action: "Put back".into(),
                            danger: false,
                            run: Box::new(move |e| e.put_home_back(&kept)),
                        });
                    }));
                }
                let kept = name.clone();
                if widgets::pill(ui, "Delete", &format!("Delete the files of {date}"), ERROR, idle).clicked() {
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Delete these files for good?".into(),
                            body: "Check first that everything you need was restored. This cannot be undone.".into(),
                            action: "Delete".into(),
                            danger: true,
                            run: Box::new(move |e| e.delete_kept_home(&kept)),
                        });
                    }));
                }
            });
        });
    }
    for s in &m.snapshots {
        ui.add_space(2.0);
        widgets::card(ui, p, |ui| {
            ui.label(RichText::new(droiddesk_runtime::storage::display_date(s.created)).size(16.0));
            ui.label(
                RichText::new(format_bytes(s.size))
                    .size(13.5)
                    .color(p.muted),
            );
            ui.horizontal(|ui| {
                let idle = m.snapshot_busy.is_none();
                let name = s.name.clone();
                let date = droiddesk_runtime::storage::display_date(s.created);
                if widgets::pill(ui, "Restore", &format!("Restore snapshot of {date}"), PRIMARY, idle).clicked() {
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Restore this snapshot?".into(),
                            body: "The Linux session will stop. The snapshot is checked first. Then its files take the place of your Linux home folder, and missing packages are installed again. The files you have now are kept until you delete them here.".into(),
                            action: "Restore".into(),
                            danger: true,
                            run: Box::new(move |e| e.restore_snapshot(&name)),
                        });
                    }));
                }
                let name = s.name.clone();
                if widgets::pill(ui, "Delete", &format!("Delete snapshot of {date}"), ERROR, idle).clicked() {
                    actions.push(Box::new(move |a| {
                        a.confirm = Some(Confirm {
                            title: "Delete snapshot?".into(),
                            body: "This backup cannot be recovered.".into(),
                            action: "Delete".into(),
                            danger: true,
                            run: Box::new(move |e| e.delete_snapshot(&name)),
                        });
                    }));
                }
            });
        });
    }
}
