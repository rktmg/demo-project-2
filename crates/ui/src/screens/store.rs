// SPDX-License-Identifier: GPL-3.0-only
use super::{home, scroll};
use crate::app::{Actions, App, Confirm, StoreTab};
use crate::theme::{Palette, ERROR, PRIMARY, SUCCESS, WARNING};
use crate::widgets::{self, Kind, Lead, Trail};
use droiddesk_core::RuntimeMode;
use droiddesk_package_manager::catalog::{self, FEATURED};
use droiddesk_runtime::Model;
use egui::{Color32, RichText, Ui};
use egui_phosphor::regular as icon;
use std::time::{Duration, Instant};

const TYPING_PAUSE: Duration = Duration::from_millis(350);

pub fn show(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if !std::mem::replace(&mut app.store_loaded, true) {
        actions.push(Box::new(|a| a.engine.load_installed()));
    }
    ui.add_space(8.0);
    widgets::heading(ui, RichText::new("Apps").size(30.0), 1);
    let updates = if m.store.upgrades.is_empty() {
        "Updates".to_owned()
    } else {
        format!("Updates ({})", m.store.upgrades.len())
    };
    let tabs = [
        (StoreTab::Discover, "Discover"),
        (StoreTab::Updates, updates.as_str()),
        (StoreTab::Installed, "Installed"),
    ];
    if let Some(tab) = widgets::segmented(ui, p, app.store_tab, &tabs) {
        app.store_tab = tab;
        match tab {
            StoreTab::Updates if !m.store.upgrades_checked => {
                actions.push(Box::new(|a| a.engine.check_upgrades(true)))
            }
            StoreTab::Installed => actions.push(Box::new(|a| a.engine.load_installed())),
            _ => {}
        }
    }
    if m.package_task.is_some() {
        home::package_task(ui, p, m, actions);
    } else if let Some(names) = &m.store.incomplete {
        incomplete(ui, p, names, actions);
    }
    match app.store_tab {
        StoreTab::Discover => discover(app, ui, p, m, actions),
        StoreTab::Updates => upgrades(app, ui, p, m, actions),
        StoreTab::Installed => installed(app, ui, p, m, actions),
    }
}

/// Row with a real icon, or a coloured letter tile until one is known.
fn package_row(
    app: &mut App,
    ui: &mut Ui,
    p: &Palette,
    package: &str,
    name: &str,
    about: &str,
    color: Color32,
    action: impl FnOnce(&mut Ui),
) {
    let engine = app.engine.clone();
    let key = format!("linux:{package}");
    let image = app
        .images
        .get(ui.ctx(), &key, || engine.package_icon(package));
    let letter: String = name
        .chars()
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .collect();
    let lead = image.map_or(Lead::Icon(&letter, color), Lead::Image);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 96.0).max(120.0);
        ui.allocate_ui(egui::vec2(width, 64.0), |ui| {
            widgets::row(ui, p, lead, name, about, Trail::None)
        });
        action(ui);
    });
}

fn install_action(ui: &mut Ui, m: &Model, package: &str, installed: bool, actions: &mut Actions) {
    if installed {
        let (rect, r) = ui.allocate_exact_size(egui::vec2(22.0, 24.0), egui::Sense::hover());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            icon::CHECK_CIRCLE,
            egui::FontId::proportional(22.0),
            SUCCESS,
        );
        widgets::describe(&r, egui::Role::Label, "Installed", |_| {});
    } else if widgets::pill(
        ui,
        "Install",
        &format!("Install {}", catalog::display_name(package)),
        PRIMARY,
        m.package_task.is_none(),
    )
    .clicked()
    {
        let package = package.to_owned();
        actions.push(Box::new(move |a| a.engine.install_package(&package)));
    }
}

fn discover(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    if widgets::text_field(ui, p, &mut app.store_query, "Search all packages", false).changed() {
        app.store_typed = Some(Instant::now());
    }
    if let Some(typed) = app.store_typed {
        if typed.elapsed() >= TYPING_PAUSE {
            app.store_typed = None;
            let query = app.store_query.clone();
            if !query.trim().is_empty() {
                actions.push(Box::new(move |a| a.engine.search_packages(&query)));
            }
        } else {
            ui.ctx().request_repaint_after(TYPING_PAUSE);
        }
    }
    let is_installed = |package: &str| m.store.installed.iter().any(|i| i.name == package);
    scroll(ui, "discover", |ui| {
        if app.store_query.trim().is_empty() {
            widgets::section(ui, p, "Recommended");
            widgets::list(ui, p, |ui| {
                for f in FEATURED {
                    let package = f.package(m.mode);
                    let color = Color32::from_rgb(f.color[0], f.color[1], f.color[2]);
                    package_row(app, ui, p, package, f.name, f.summary, color, |ui| {
                        install_action(ui, m, package, is_installed(package), actions)
                    });
                }
            });
            if m.mode == RuntimeMode::Native {
                widgets::section(ui, p, "More software");
                widgets::list(ui, p, |ui| {
                    package_row(
                        app,
                        ui,
                        p,
                        "debian",
                        "Debian container",
                        "Adds everything from Debian's apt",
                        Color32::from_rgb(0xD7, 0x0A, 0x53),
                        |ui| {
                            install_action(ui, m, "debian", is_installed("debian"), actions);
                        },
                    );
                });
            }
            return;
        }
        if let Some(e) = &m.store.error {
            widgets::wrapped(ui, RichText::new(e).color(ERROR));
        } else if m.store.searching || app.store_typed.is_some() {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| widgets::spinner(ui, 32.0, PRIMARY, p.raised));
        } else if m.store.results.is_empty() {
            empty(
                ui,
                p,
                icon::MAGNIFYING_GLASS,
                "No matching packages",
                "Try a shorter or different name.",
            );
        } else {
            widgets::list(ui, p, |ui| {
                for item in &m.store.results {
                    let name = catalog::display_name(&item.name);
                    package_row(
                        app,
                        ui,
                        p,
                        &item.name,
                        &name,
                        &item.description,
                        PRIMARY,
                        |ui| install_action(ui, m, &item.name, item.installed, actions),
                    );
                }
            });
        }
    });
}

/// Stays until it is true no more, so that nobody takes a half updated system for a good one.
fn incomplete(ui: &mut Ui, p: &Palette, names: &[String], actions: &mut Actions) {
    ui.add_space(4.0);
    widgets::card(ui, p, |ui| {
        ui.horizontal(|ui| {
            widgets::glyph(ui, icon::WARNING_CIRCLE, 22.0, WARNING);
            ui.label(RichText::new("An installation was interrupted").size(17.0));
        });
        let shown = names
            .iter()
            .take(6)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let text = match names.len() {
            0 => "The package database has to be brought in order.".to_owned(),
            n if n > 6 => format!("Incomplete: {shown} and {} more.", n - 6),
            _ => format!("Incomplete: {shown}."),
        };
        widgets::wrapped(ui, RichText::new(text).size(14.0).color(p.muted));
        if widgets::button(ui, p, "Repair", Kind::Primary, true).clicked() {
            actions.push(Box::new(|a| a.engine.repair_packages()));
        }
    });
}

fn empty(ui: &mut Ui, p: &Palette, glyph: &str, title: &str, hint: &str) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        widgets::glyph(ui, glyph, 44.0, p.muted);
        ui.label(RichText::new(title).size(18.0));
        ui.label(RichText::new(hint).size(14.5).color(p.muted));
    });
}

fn upgrades(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    let idle = m.package_task.is_none() && !m.store.checking_upgrades;
    scroll(ui, "upgrades", |ui| {
        if m.store.checking_upgrades && m.store.upgrades.is_empty() {
            ui.add_space(48.0);
            ui.vertical_centered(|ui| {
                widgets::spinner(ui, 32.0, PRIMARY, p.raised);
                ui.label(RichText::new("Checking for updates...").color(p.muted));
            });
            return;
        }
        if let Some(e) = &m.store.upgrades_error {
            ui.add_space(8.0);
            widgets::wrapped(ui, RichText::new(e).color(ERROR));
            ui.add_space(8.0);
        }
        if m.store.upgrades.is_empty()
            && m.store.incomplete.is_none()
            && m.store.upgrades_error.is_none()
        {
            empty(
                ui,
                p,
                icon::CHECK_CIRCLE,
                "Everything is up to date",
                "Core desktop packages are updated with DroidDesk itself.",
            );
            ui.add_space(12.0);
        } else if !m.store.upgrades.is_empty() {
            ui.add_space(4.0);
            if widgets::button(ui, p, "Update all", Kind::Primary, idle).clicked() {
                actions.push(Box::new(|a| a.engine.upgrade_all()));
            }
            ui.add_space(4.0);
            widgets::list(ui, p, |ui| {
                for u in &m.store.upgrades {
                    let versions = format!("{} to {}", u.installed, u.available);
                    widgets::row(
                        ui,
                        p,
                        Lead::Icon(icon::PACKAGE, PRIMARY),
                        &catalog::display_name(&u.name),
                        &versions,
                        Trail::None,
                    );
                }
            });
        }
        if !m.store.history.is_empty() {
            widgets::section(ui, p, "Recent updates");
            for c in &m.store.history {
                let name = catalog::display_name(&c.name);
                let about = format!(
                    "{} to {} on {}{}",
                    c.from,
                    c.to,
                    c.date,
                    if c.available {
                        ""
                    } else {
                        ". The earlier version is not offered any more"
                    }
                );
                package_row(app, ui, p, &c.name, &name, &about, PRIMARY, |ui| {
                    if c.available
                        && widgets::pill(
                            ui,
                            "Go back",
                            &format!("Go back to the earlier version of {name}"),
                            PRIMARY,
                            idle,
                        )
                        .clicked()
                    {
                        let (change, name) = (c.clone(), name.clone());
                        actions.push(Box::new(move |a| {
                            a.confirm = Some(Confirm {
                                title: format!("Go back to {name} {}?", change.from),
                                body: format!("Version {} is downloaded again and replaces {}. \"Update all\" would install the newer one again. Your files are not changed, but a program may not read what its newer version wrote.", change.from, change.to),
                                action: "Go back".into(),
                                danger: false,
                                run: Box::new(move |e| e.go_back(&change)),
                            });
                        }));
                    }
                });
            }
            ui.add_space(8.0);
        }
        if widgets::button(ui, p, "Check again", Kind::Quiet, idle).clicked() {
            actions.push(Box::new(|a| a.engine.check_upgrades(true)));
        }
    });
}

fn installed(app: &mut App, ui: &mut Ui, p: &Palette, m: &Model, actions: &mut Actions) {
    scroll(ui, "installed", |ui| {
        if m.store.installed.is_empty() {
            return empty(
                ui,
                p,
                icon::PACKAGE,
                "Nothing installed yet",
                "Apps you add appear here.",
            );
        }
        ui.add_space(4.0);
        widgets::list(ui, p, |ui| {
            for item in &m.store.installed {
                let name = if item.name == "debian" {
                    "Debian container".to_owned()
                } else {
                    catalog::display_name(&item.name)
                };
                let about = if item.version.is_empty() {
                    item.description.clone()
                } else {
                    format!("{} · {}", item.version, item.section)
                };
                let removable = item.removable() && item.name != "debian";
                package_row(app, ui, p, &item.name, &name, &about, PRIMARY, |ui| {
                    if removable
                        && widgets::pill(
                            ui,
                            "Remove",
                            &format!("Remove {name}"),
                            ERROR,
                            m.package_task.is_none(),
                        )
                        .clicked()
                    {
                        let (package, name) = (item.name.clone(), name.clone());
                        actions.push(Box::new(move |a| {
                            a.confirm = Some(Confirm {
                                title: format!("Remove {name}?"),
                                body: "Packages that depend on it are removed as well.".into(),
                                action: "Remove".into(),
                                danger: true,
                                run: Box::new(move |e| e.remove_package(&package)),
                            });
                        }));
                    }
                });
            }
        });
    });
}
