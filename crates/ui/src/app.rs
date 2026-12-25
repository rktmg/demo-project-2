// SPDX-License-Identifier: GPL-3.0-only
//! Navigation and everything that surrounds the screens.
use crate::images::Images;
use crate::theme::{self, Palette};
use crate::widgets::{self, Kind};
use crate::{screens, Insets};
use droiddesk_core::{DesktopEnv, Distro};
use droiddesk_runtime::model::{Model, Tone};
use droiddesk_runtime::search::Item;
use droiddesk_runtime::Engine;
use egui::{vec2, Align2, Context, FontId, RichText};
use egui_phosphor::regular as icon;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Home,
    Apps,
    Terminal,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Tools,
    Storage,
    About,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreTab {
    Discover,
    Updates,
    Installed,
}

/// A question the user must answer before something happens.
pub struct Confirm {
    pub title: String,
    pub body: String,
    pub action: String,
    pub danger: bool,
    pub run: Box<dyn FnOnce(&Engine) + Send>,
}

/// Work to do after the frame, when the model is no longer locked.
pub type Actions = Vec<Box<dyn FnOnce(&mut App) + Send>>;

pub struct App {
    pub(crate) engine: Engine,
    pub(crate) images: Images,
    pub(crate) tab: Tab,
    pub(crate) page: Option<Page>,
    pub(crate) store_tab: StoreTab,
    pub(crate) store_query: String,
    pub(crate) store_typed: Option<Instant>,
    pub(crate) store_loaded: bool,
    pub(crate) command: String,
    pub(crate) history: Vec<String>,
    pub(crate) history_at: usize,
    pub(crate) search: String,
    pub(crate) search_results: Vec<Item>,
    pub(crate) dock_search: String,
    pub(crate) adding_to_dock: bool,
    pub(crate) setup_options: bool,
    pub(crate) use_root: bool,
    pub(crate) distro: Distro,
    pub(crate) desktop: DesktopEnv,
    /// Settings show the choice of desktops.
    pub(crate) changing_desktop: bool,
    pub(crate) confirm: Option<Confirm>,
    palette: Option<Palette>,
    pub system_dark: bool,
    /// What the platform should copy to the clipboard.
    pub copied: Option<String>,
}

impl App {
    pub fn new(engine: Engine, ctx: &Context) -> Self {
        crate::fonts::install(ctx);
        let s = engine.settings();
        Self {
            engine,
            images: Images::default(),
            tab: Tab::Home,
            page: None,
            store_tab: StoreTab::Discover,
            store_query: String::new(),
            store_typed: None,
            store_loaded: false,
            command: String::new(),
            history: vec![],
            history_at: 0,
            search: String::new(),
            search_results: vec![],
            dock_search: String::new(),
            adding_to_dock: false,
            setup_options: false,
            use_root: true,
            distro: s.distro,
            desktop: s.desktop,
            changing_desktop: false,
            confirm: None,
            palette: None,
            system_dark: true,
            copied: None,
        }
    }

    pub fn open(&mut self, tab: Tab) {
        self.tab = tab;
        self.page = None;
    }

    pub fn open_page(&mut self, page: Page) {
        self.page = Some(page);
        match page {
            Page::Storage => self.engine.measure_storage(),
            Page::Tools => self.search_results = self.engine.search_everything(&self.search),
            Page::About => {}
        }
    }

    #[doc(hidden)]
    pub fn open_page_storage_for_tests(&mut self) {
        self.open_page(Page::Storage);
    }

    /// True when the light status-bar icons are readable.
    pub fn is_dark(&self) -> bool {
        self.palette.is_none_or(|p| p.dark)
    }

    /// Android's back gesture. False means the app has nothing left to close.
    pub fn back(&mut self) -> bool {
        if self.confirm.take().is_some()
            || std::mem::take(&mut self.adding_to_dock)
            || self.page.take().is_some()
        {
            return true;
        }
        let (question, prompt, failed) = {
            let m = self.engine.model();
            (
                m.setup_question.is_some(),
                m.update.prompt,
                m.setup_error.is_some() || m.setup_done,
            )
        };
        if question {
            self.engine.answer_setup(false);
            return true;
        }
        if prompt {
            self.engine.dismiss_update(false);
            return true;
        }
        if failed {
            self.engine.dismiss_setup();
            return true;
        }
        if std::mem::take(&mut self.setup_options) {
            return true;
        }
        if self.tab != Tab::Home {
            self.tab = Tab::Home;
            return true;
        }
        false
    }

    pub fn update(&mut self, ui: &mut egui::Ui, insets: Insets) {
        let ctx = &ui.ctx().clone();
        let palette = theme::palette(self.engine.settings().theme, self.system_dark);
        if self.palette != Some(palette) {
            theme::apply(ctx, &palette);
            self.palette = Some(palette);
        }
        let p = palette;
        let mut actions: Actions = vec![];
        let engine = self.engine.clone();
        {
            let m = engine.model();
            let setting_up = m.setup.is_some() || m.setup_done;
            let welcome = !m.is_set_up() || setting_up;
            let bottom = insets.bottom.max(insets.keyboard);
            if !welcome && self.page.is_none() && insets.keyboard == 0.0 {
                self.tab_bar(ui, &p, insets.bottom);
            }
            // Panels end at the tab bar; without one, keep clear of the keyboard or gesture bar.
            let reserve = if welcome || self.page.is_some() || insets.keyboard > 0.0 {
                bottom + 8.0
            } else {
                0.0
            };
            let frame = egui::Frame::new()
                .fill(p.background)
                .inner_margin(egui::Margin {
                    left: 16,
                    right: 16,
                    top: (insets.top + 8.0).min(120.0) as i8,
                    bottom: 0,
                });
            if reserve > 0.0 {
                // A margin is limited to 127 points, less than a keyboard.
                egui::Panel::bottom("reserve")
                    .frame(egui::Frame::new().fill(p.background))
                    .show_separator_line(false)
                    .exact_size(reserve)
                    .show(ui, |_| {});
            }
            egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                if welcome {
                    screens::setup::show(self, ui, &p, &m, &mut actions);
                } else if let Some(page) = self.page {
                    self.page_header(ui, &p, page, &mut actions);
                    match page {
                        Page::Tools => screens::tools::show(self, ui, &p, &m, &mut actions),
                        Page::Storage => screens::storage::show(ui, &p, &m, &mut actions),
                        Page::About => screens::about::show(ui, &p, &m, &mut actions),
                    }
                } else {
                    match self.tab {
                        Tab::Home => screens::home::show(self, ui, &p, &m, &mut actions),
                        Tab::Apps => screens::store::show(self, ui, &p, &m, &mut actions),
                        Tab::Terminal => screens::terminal::show(self, ui, &p, &m, &mut actions),
                        Tab::Settings => screens::settings::show(self, ui, &p, &m, &mut actions),
                    }
                }
            });
            self.notice(ctx, &p, &m, insets);
            self.dialogs(ctx, &p, &m, &mut actions);
        }
        for action in actions {
            action(self);
        }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui, p: &Palette, inset: f32) {
        egui::Panel::bottom("tabs")
            .frame(egui::Frame::new().fill(p.card))
            .show_separator_line(false)
            .exact_size(62.0 + inset)
            .show(ui, |ui| {
                let tabs = [
                    (Tab::Home, icon::HOUSE, "Home"),
                    (Tab::Apps, icon::STOREFRONT, "Apps"),
                    (Tab::Terminal, icon::TERMINAL_WINDOW, "Terminal"),
                    (Tab::Settings, icon::GEAR, "Settings"),
                ];
                let rect = ui.max_rect();
                let width = rect.width() / tabs.len() as f32;
                for (i, (tab, glyph, label)) in tabs.into_iter().enumerate() {
                    let part = egui::Rect::from_min_size(
                        rect.min + vec2(width * i as f32, 0.0),
                        vec2(width, 62.0),
                    );
                    let response =
                        ui.interact(part, ui.scope_id().with(label), egui::Sense::click());
                    widgets::describe(&response, egui::Role::Tab, label, |n| {
                        n.set_selected(tab == self.tab)
                    });
                    let color = if tab == self.tab {
                        theme::PRIMARY
                    } else {
                        p.muted
                    };
                    let c = part.center();
                    ui.painter().text(
                        c - vec2(0.0, 9.0),
                        Align2::CENTER_CENTER,
                        glyph,
                        FontId::proportional(24.0),
                        color,
                    );
                    ui.painter().text(
                        c + vec2(0.0, 15.0),
                        Align2::CENTER_CENTER,
                        label,
                        FontId::proportional(12.0),
                        color,
                    );
                    if response.clicked() {
                        self.open(tab);
                    }
                }
            });
    }

    fn page_header(&mut self, ui: &mut egui::Ui, p: &Palette, page: Page, actions: &mut Actions) {
        let title = match page {
            Page::Tools => "Desktop Tools",
            Page::Storage => "Storage",
            Page::About => "About",
        };
        ui.horizontal(|ui| {
            if widgets::icon_button(ui, p, icon::CARET_LEFT, "Back").clicked() {
                actions.push(Box::new(|a| {
                    a.back();
                }));
            }
            widgets::heading(ui, RichText::new(title).size(22.0), 1);
        });
        ui.add_space(4.0);
    }

    fn notice(&self, ctx: &Context, p: &Palette, m: &Model, insets: Insets) {
        const VISIBLE: Duration = Duration::from_millis(4500);
        let Some(n) = m.notice.as_ref().filter(|n| n.at.elapsed() < VISIBLE) else {
            return;
        };
        ctx.request_repaint_after(VISIBLE - n.at.elapsed());
        let (glyph, color) = match n.tone {
            Tone::Info => (icon::INFO, theme::PRIMARY),
            Tone::Success => (icon::CHECK_CIRCLE, theme::SUCCESS),
            Tone::Error => (icon::WARNING_CIRCLE, theme::ERROR),
        };
        egui::Area::new(egui::Id::unique("notice"))
            .order(egui::Order::Tooltip)
            .anchor(
                Align2::CENTER_BOTTOM,
                vec2(0.0, -(insets.bottom.max(insets.keyboard) + 76.0)),
            )
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(p.raised)
                    .corner_radius(14.0)
                    .inner_margin(egui::Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        ui.set_max_width(ctx.content_rect().width() - 64.0);
                        ui.horizontal_top(|ui| {
                            widgets::glyph(ui, glyph, 20.0, color);
                            widgets::status(
                                ui,
                                RichText::new(droiddesk_core::text::tail(&n.text, 300)).size(14.5),
                                false,
                            );
                        });
                    });
            });
    }

    fn dialogs(&mut self, ctx: &Context, p: &Palette, m: &Model, actions: &mut Actions) {
        if let Some(c) = &self.confirm {
            let mut answer = None;
            sheet(ctx, "confirm", |ui| {
                widgets::heading(ui, RichText::new(&c.title).size(20.0), 1);
                widgets::wrapped(ui, RichText::new(&c.body).size(15.0).color(p.muted));
                ui.add_space(6.0);
                if widgets::button(
                    ui,
                    p,
                    &c.action,
                    if c.danger {
                        Kind::Danger
                    } else {
                        Kind::Primary
                    },
                    true,
                )
                .clicked()
                {
                    answer = Some(true);
                }
                if widgets::button(ui, p, "Cancel", Kind::Quiet, true).clicked() {
                    answer = Some(false);
                }
            });
            if let (Some(yes), Some(c)) = (answer, answer.and_then(|_| self.confirm.take())) {
                if yes {
                    actions.push(Box::new(move |a| (c.run)(&a.engine)));
                }
            }
        } else if m.setup_question.is_some() {
            screens::setup::question(ctx, p, actions);
        } else if m.update.prompt {
            screens::update::show(ctx, p, m, actions);
        }
    }
}

/// Modal panel in the middle of the screen.
pub fn sheet(ctx: &Context, id: &str, add: impl FnOnce(&mut egui::Ui)) {
    let frame = egui::Frame::window(&ctx.global_style()).inner_margin(20);
    egui::Modal::new(egui::Id::unique(id))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 88.0).min(420.0));
            ui.spacing_mut().item_spacing.y = 10.0;
            add(ui);
        });
}
