mod activity;
mod broadcast;
mod browser;
mod context_cards;
mod downloads;
mod model;
mod notify;
mod presets;
mod proxy;
mod storage;
mod tabs;
mod theme;
mod tools_panel;
mod url_policy;

use broadcast::plan_broadcast;
use browser::BrowserRegistry;
use gtk::gio::prelude::ActionMapExt;
use gtk4 as gtk;
use model::ThemePreference;
use presets::{CUSTOM_PRESET_LABEL, SplitState, default_preset, presets, resolve_account_url};
use std::{cell::RefCell, path::PathBuf, rc::Rc};
use storage::ConfigStore;
use theme::ThemeController;
use webkit6::prelude::*;

fn main() -> gtk::glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("io.github.uki1206.MuseDesk")
        .build();

    app.connect_activate(build_window);
    app.run()
}

// Headerless navigation: there is no toolbar any more, so
// back/forward/reload/zoom/find live on keyboard shortcuts
// (see the key controller in build_window) and on the WebView
// context menu (see src/browser.rs). Nothing here needs to
// track a toolbar button's enabled state.

/// Position the split separator from the split paned widget's own
/// allocated width. The old code used the window width, which is
/// still 0 before the window is shown, so the left pane came out
/// only a few pixels wide.
fn position_split(paned: &gtk::Paned, ratio: f64) {
    let width = paned.width();
    let basis = if width > 200 { width as f64 } else { 900.0 };
    paned.set_position((basis * ratio.clamp(0.25, 0.75)).round() as i32);
}

fn build_window(app: &gtk::Application) {
    let store = match ConfigStore::open() {
        Ok(store) => Rc::new(RefCell::new(store)),
        Err(error) => {
            eprintln!("Could not open MuseDesk configuration: {error}");
            return;
        }
    };

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title("MuseDesk")
        .default_width(1280)
        .default_height(820)
        .build();
    window.set_size_request(940, 620);

    let theme_controller = ThemeController::install(
        &gtk::prelude::WidgetExt::display(&window),
        store.borrow().config().theme,
    );

    let status = gtk::Label::new(Some(
        "Account sessions are isolated and lazy-loaded. Open profiles stay resident until exit.",
    ));
    // Recent activity: every status message is kept here (capped),
    // seeded with the last important status from the previous run.
    let status_history = Rc::new(RefCell::new(activity::StatusHistory::new()));
    {
        let last = store.borrow().config().last_important_status.clone();
        if !last.trim().is_empty() {
            status_history.borrow_mut().push(&last);
        }
    }
    status.set_xalign(0.0);
    status.set_ellipsize(gtk::pango::EllipsizeMode::End);
    status.set_max_width_chars(200);
    status.add_css_class("status");

    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 12);
    sidebar.set_width_request(280);
    sidebar.set_size_request(280, -1);
    sidebar.add_css_class("sidebar");

    let header = gtk::Box::new(gtk::Orientation::Horizontal, 11);
    let brand_mark = gtk::Label::new(Some("M"));
    brand_mark.set_halign(gtk::Align::Center);
    brand_mark.set_valign(gtk::Align::Center);
    brand_mark.set_xalign(0.5);
    brand_mark.set_yalign(0.5);
    brand_mark.add_css_class("brand-mark");

    let titles = gtk::Box::new(gtk::Orientation::Vertical, 1);
    let brand = gtk::Label::new(Some("MuseDesk"));
    brand.set_xalign(0.0);
    brand.add_css_class("brand");
    let subtitle = gtk::Label::new(Some("AI account workspace"));
    subtitle.set_xalign(0.0);
    subtitle.add_css_class("subtitle");
    titles.append(&brand);
    titles.append(&subtitle);
    header.append(&brand_mark);
    header.append(&titles);
    sidebar.append(&header);

    let add_account_button = gtk::Button::with_label("+  Add account");
    add_account_button.add_css_class("primary-button");
    sidebar.append(&add_account_button);

    let backup_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    backup_buttons.set_homogeneous(true);
    let import_button = gtk::Button::with_label("Import");
    import_button.set_tooltip_text(Some(
        "Import account metadata and saved login sessions from a backup folder",
    ));
    import_button.add_css_class("secondary-button");
    let export_button = gtk::Button::with_label("Export");
    export_button.set_tooltip_text(Some(
        "Export accounts and saved login sessions to a private backup folder",
    ));
    export_button.add_css_class("secondary-button");
    backup_buttons.append(&import_button);
    backup_buttons.append(&export_button);
    sidebar.append(&backup_buttons);

    let account_list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let account_scroll = gtk::ScrolledWindow::new();
    account_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    account_scroll.set_vexpand(true);
    account_scroll.set_min_content_height(110);
    account_scroll.set_child(Some(&account_list));
    sidebar.append(&account_scroll);

    // The sidebar shows only accounts by default. Tabs,
    // Appearance, Group filter, Split view and Workspace tools
    // live in one Tools panel below, hidden until the user opens
    // it with the Tools button — see tools_panel.rs.
    let tools_panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
    tools_panel.add_css_class("tools-panel");
    let tabs_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let tabs_label = gtk::Label::new(Some("Tabs"));
    tabs_label.set_xalign(0.0);
    tabs_label.add_css_class("section-label");
    let tab_list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    tabs_section.append(&tabs_label);
    tabs_section.append(&tab_list);
    tools_panel.append(&tabs_section);

    let sidebar_divider = gtk::Separator::new(gtk::Orientation::Horizontal);
    sidebar_divider.add_css_class("sidebar-divider");
    tools_panel.append(&sidebar_divider);

    let (theme_selector, theme_segments) = build_theme_selector(&store, &theme_controller, &status);
    tools_panel.append(&theme_selector);

    // Group filter: All groups, or one workspace group.
    let group_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let group_label = gtk::Label::new(Some("Group filter"));
    group_label.set_xalign(0.0);
    group_label.add_css_class("section-label");
    // DropDown, not ComboBoxText: the ComboBoxText field rendered
    // as a white native field in dark mode. A DropDown button
    // follows the app palette in both themes.
    let group_filter = gtk::DropDown::from_strings(&["All groups"]);
    group_filter.add_css_class("group-filter");
    group_filter.set_tooltip_text(Some("Show only one workspace group"));
    group_section.append(&group_label);
    group_section.append(&group_filter);
    let group_actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    group_actions.set_homogeneous(true);
    let hibernate_group_button = gtk::Button::with_label("Hibernate group");
    hibernate_group_button.set_tooltip_text(Some("Close this group's views to save memory. Busy accounts (loading or downloading) are skipped, never force-closed."));
    hibernate_group_button.add_css_class("secondary-button");
    let wake_group_button = gtk::Button::with_label("Wake group");
    wake_group_button.set_tooltip_text(Some("Reopen this group's accounts from their saved tabs"));
    wake_group_button.add_css_class("secondary-button");
    group_actions.append(&hibernate_group_button);
    group_actions.append(&wake_group_button);
    group_section.append(&group_actions);
    tools_panel.append(&group_section);

    // Split-screen controls.
    let split_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let split_label = gtk::Label::new(Some("Split view"));
    split_label.set_xalign(0.0);
    split_label.add_css_class("section-label");
    let split_toggle = gtk::ToggleButton::with_label("Split: Off");
    split_toggle.add_css_class("secondary-button");
    let split_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 25.0, 75.0, 5.0);
    split_scale.set_value(50.0);
    split_scale.set_tooltip_text(Some("Left pane width, 25–75%"));
    split_scale.set_sensitive(false);
    let split_right_label = gtk::Label::new(Some("Right pane account"));
    split_right_label.set_xalign(0.0);
    split_right_label.add_css_class("section-label");
    let split_right_combo = gtk::ComboBoxText::new();
    split_right_combo.add_css_class("group-filter");
    split_right_combo.set_tooltip_text(Some("Account shown in the right pane"));
    split_section.append(&split_label);
    split_section.append(&split_toggle);
    split_section.append(&split_scale);
    split_section.append(&split_right_label);
    split_section.append(&split_right_combo);
    tools_panel.append(&split_section);

    // Workspace tools: context cards, prompt broadcast, downloads.
    let tools_section = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let tools_label = gtk::Label::new(Some("Workspace"));
    tools_label.set_xalign(0.0);
    tools_label.add_css_class("section-label");
    let cards_button = gtk::Button::with_label("Context cards");
    cards_button.add_css_class("secondary-button");
    let broadcast_button = gtk::Button::with_label("Broadcast prompt…");
    broadcast_button.add_css_class("secondary-button");
    let downloads_button = gtk::Button::with_label("Download folder…");
    downloads_button.add_css_class("secondary-button");
    let downloads_history_button = gtk::Button::with_label("Downloads…");
    downloads_history_button.add_css_class("secondary-button");
    downloads_history_button.set_tooltip_text(Some(
        "Finished and failed downloads, with Open and Show in folder",
    ));
    let activity_button = gtk::Button::with_label("Recent activity…");
    activity_button.add_css_class("secondary-button");
    activity_button.set_tooltip_text(Some(
        "Status messages, including important ones that stay on the pill",
    ));
    tools_section.append(&tools_label);
    tools_section.append(&cards_button);
    tools_section.append(&broadcast_button);
    tools_section.append(&downloads_button);
    tools_section.append(&downloads_history_button);
    tools_section.append(&activity_button);
    tools_panel.append(&tools_section);

    // One button opens the Tools panel; it starts closed, so the
    // sidebar is only the brand, Add account, Import/Export and
    // the account list. The panel is a Revealer in the sidebar
    // (not a dialog covering the Muse page), with its own scroll
    // area so it never pushes the account list off-screen.
    let tools_state = Rc::new(RefCell::new(tools_panel::ToolsPanelState::new()));
    let tools_button = gtk::ToggleButton::with_label("Tools ▸");
    tools_button.set_tooltip_text(Some(
        "Show tabs, appearance, groups, split view and workspace tools",
    ));
    tools_button.add_css_class("secondary-button");
    let tools_scroll = gtk::ScrolledWindow::new();
    tools_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    tools_scroll.set_min_content_height(200);
    tools_scroll.set_vexpand(true);
    tools_scroll.set_child(Some(&tools_panel));
    let tools_revealer = gtk::Revealer::new();
    tools_revealer.set_transition_type(gtk::RevealerTransitionType::SlideDown);
    tools_revealer.set_reveal_child(false);
    tools_revealer.set_child(Some(&tools_scroll));
    {
        let state = Rc::clone(&tools_state);
        let revealer = tools_revealer.clone();
        // toggled, not clicked: set_active() (used by the Esc
        // handler and the screenshot hook) only emits toggled.
        tools_button.connect_toggled(move |button| {
            // The ToggleButton already flipped its active state
            // for this toggle, so flip the panel state with it.
            let open = state.borrow_mut().toggle();
            button.set_label(if open { "Tools ▾" } else { "Tools ▸" });
            revealer.set_reveal_child(open);
        });
    }
    sidebar.append(&tools_button);
    sidebar.append(&tools_revealer);

    let stage = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stage.set_hexpand(true);
    stage.set_vexpand(true);
    stage.set_size_request(580, -1);
    stage.add_css_class("stage");

    // Find-in-page bar, hidden until Find is opened.
    let find_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    find_bar.set_halign(gtk::Align::Center);
    find_bar.set_valign(gtk::Align::Start);
    find_bar.set_margin_top(10);
    find_bar.add_css_class("find-overlay");
    find_bar.set_visible(false);
    let find_entry = gtk::Entry::new();
    find_entry.set_hexpand(true);
    find_entry.set_placeholder_text(Some("Find in page…"));
    let find_next_button = gtk::Button::with_label("Next");
    find_next_button.add_css_class("secondary-button");
    let find_prev_button = gtk::Button::with_label("Prev");
    find_prev_button.add_css_class("secondary-button");
    let find_close_button = gtk::Button::with_label("×");
    find_close_button.add_css_class("secondary-button");
    find_bar.append(&find_entry);
    find_bar.append(&find_next_button);
    find_bar.append(&find_prev_button);
    find_bar.append(&find_close_button);

    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let empty_card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    empty_card.set_halign(gtk::Align::Center);
    empty_card.set_valign(gtk::Align::Center);
    empty_card.add_css_class("empty-card");
    let empty_title = gtk::Label::new(Some("No account open"));
    empty_title.set_justify(gtk::Justification::Center);
    empty_title.add_css_class("empty-title");
    let empty_state = gtk::Label::new(Some(
        "Choose an account to open its private browser session.",
    ));
    empty_state.set_wrap(true);
    empty_state.set_justify(gtk::Justification::Center);
    empty_state.set_max_width_chars(42);
    empty_state.add_css_class("empty-state");
    let empty_hint = gtk::Label::new(Some(
        "Add an account from the sidebar — each account keeps its own logins, cookies and profile.",
    ));
    empty_hint.set_wrap(true);
    empty_hint.set_justify(gtk::Justification::Center);
    empty_hint.set_max_width_chars(48);
    empty_hint.add_css_class("empty-hint");
    empty_card.append(&empty_title);
    empty_card.append(&empty_state);
    empty_card.append(&empty_hint);
    stack.add_named(&empty_card, Some("empty"));
    stack.set_visible_child_name("empty");

    // Secondary pane for split-screen. It is hidden until split view
    // is enabled with two different accounts.
    let secondary_stack = gtk::Stack::new();
    secondary_stack.set_hexpand(true);
    secondary_stack.set_vexpand(true);
    let secondary_empty = gtk::Label::new(Some("Split view is off."));
    secondary_empty.add_css_class("empty-state");
    secondary_stack.add_named(&secondary_empty, Some("empty"));
    secondary_stack.set_visible_child_name("empty");

    let primary_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    primary_box.set_hexpand(true);
    primary_box.set_vexpand(true);
    primary_box.set_size_request(260, -1);
    primary_box.append(&stack);
    let secondary_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    secondary_box.set_hexpand(true);
    secondary_box.set_vexpand(true);
    secondary_box.set_size_request(260, -1);
    secondary_box.append(&secondary_stack);
    secondary_box.set_visible(false);

    let split_paned = gtk::Paned::new(gtk::Orientation::Horizontal);
    split_paned.add_css_class("split-paned");
    split_paned.set_wide_handle(true);
    split_paned.set_start_child(Some(&primary_box));
    split_paned.set_end_child(Some(&secondary_box));
    split_paned.set_shrink_start_child(false);
    split_paned.set_shrink_end_child(false);
    split_paned.set_hexpand(true);
    split_paned.set_vexpand(true);

    // Transient status overlay: a small pill floating over the
    // bottom of the page. It appears when the status text changes
    // (loading, error, download, ...) and hides itself a few
    // seconds later, so there is no permanent bar under the page.
    let status_pill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    status_pill.add_css_class("status-overlay");
    status_pill.set_halign(gtk::Align::Center);
    status_pill.set_valign(gtk::Align::End);
    status_pill.set_margin_bottom(12);
    status_pill.set_visible(false);
    status_pill.append(&status);
    // Important messages stay on the pill until the user closes
    // it, so a finished download is never silently lost.
    let status_close_button = gtk::Button::with_label("×");
    status_close_button.set_tooltip_text(Some("Dismiss"));
    status_close_button.add_css_class("status-close-button");
    status_pill.append(&status_close_button);
    {
        let pill = status_pill.clone();
        status_close_button.connect_clicked(move |_| {
            pill.set_visible(false);
        });
    }

    // Full-bleed stage: the split panes are the only child of
    // the stage. Find and status float over the page as overlays.
    let stage_overlay = gtk::Overlay::new();
    stage_overlay.set_hexpand(true);
    stage_overlay.set_vexpand(true);
    stage_overlay.set_child(Some(&split_paned));
    stage_overlay.add_overlay(&find_bar);
    stage_overlay.add_overlay(&status_pill);
    stage.append(&stage_overlay);

    // Show the status pill whenever the status text changes.
    // Ordinary messages hide themselves after a few seconds of
    // quiet; important ones (download finished/failed, broadcast
    // results, errors) stay visible until the user dismisses the
    // pill, and every message is kept in the recent-activity
    // history so nothing is silently lost.
    {
        let pill = status_pill.clone();
        let generation = Rc::new(std::cell::Cell::new(0u32));
        let generation_for_notify = Rc::clone(&generation);
        let history_for_notify = Rc::clone(&status_history);
        let store_for_notify = Rc::clone(&store);
        status.connect_notify_local(Some("text"), move |label, _| {
            let text = label.text().to_string();
            history_for_notify.borrow_mut().push(&text);
            let important = activity::is_important_status(&text);
            if important {
                let _ = store_for_notify
                    .borrow_mut()
                    .set_last_important_status(&text);
            }
            pill.set_visible(true);
            if important {
                return;
            }
            let next = generation_for_notify.get() + 1;
            generation_for_notify.set(next);
            let pill_for_timeout = pill.clone();
            let generation_for_timeout = Rc::clone(&generation_for_notify);
            gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(4), move || {
                if generation_for_timeout.get() == next {
                    pill_for_timeout.set_visible(false);
                }
            });
        });
    }

    let layout = gtk::Paned::new(gtk::Orientation::Horizontal);
    layout.set_start_child(Some(&sidebar));
    layout.set_end_child(Some(&stage));
    layout.set_position(280);
    layout.set_wide_handle(true);
    layout.set_shrink_start_child(false);
    layout.set_shrink_end_child(false);
    layout.add_css_class("workspace");
    layout.set_margin_start(14);
    layout.set_margin_end(14);
    layout.set_margin_top(14);
    layout.set_margin_bottom(14);
    window.set_child(Some(&layout));

    let browsers = Rc::new(RefCell::new(BrowserRegistry::new(stack, app.clone())));
    browsers
        .borrow_mut()
        .set_secondary_stack(secondary_stack.clone());
    if let Some(dir) = download_dir_from_config(&store) {
        browsers.borrow_mut().set_download_dir(dir);
    }
    downloads_button.set_tooltip_text(Some(&format!(
        "Current download folder: {}",
        browsers.borrow().download_dir().display()
    )));

    // Context-menu zoom persists per account, exactly like
    // keyboard zoom: the registry reports the new level and the
    // UI layer saves it.
    {
        let store_for_zoom = Rc::clone(&store);
        let status_for_zoom = status.clone();
        browsers
            .borrow_mut()
            .set_zoom_changed_callback(Rc::new(move |account_id, zoom| {
                if let Err(error) = store_for_zoom.borrow_mut().set_zoom(&account_id, zoom) {
                    status_for_zoom
                        .set_text(&format!("Zoom changed, but could not be saved: {error}"));
                }
            }));
    }
    // Finished/failed downloads are persisted into the download
    // history as soon as WebKit reports them.
    {
        let store_for_download = Rc::clone(&store);
        browsers
            .borrow_mut()
            .set_download_recorded_callback(Rc::new(move |record| {
                let _ = store_for_download.borrow_mut().add_download_record(record);
            }));
    }

    // Rebuild the sidebar tab list (deferred to idle) whenever
    // the active tab's title changes, so loaded page titles
    // replace the URL instead of going stale until the next switch.
    {
        let browsers_for_title = Rc::clone(&browsers);
        let store_for_title = Rc::clone(&store);
        let status_for_title = status.clone();
        let window_for_title = window.clone();
        let tab_list_for_title = tab_list.clone();
        browsers
            .borrow_mut()
            .set_title_changed_callback(Rc::new(move || {
                let browsers = Rc::clone(&browsers_for_title);
                let store = Rc::clone(&store_for_title);
                let status = status_for_title.clone();
                let window = window_for_title.clone();
                let tab_list = tab_list_for_title.clone();
                gtk::glib::idle_add_local_once(move || {
                    rebuild_tab_list(&tab_list, &browsers, &store, &status, &window);
                });
            }));
    }

    let row_ui = RowUi {
        list: account_list.clone(),
        store: Rc::clone(&store),
        browsers: Rc::clone(&browsers),
        status: status.clone(),
        window: window.clone(),
        tab_list: tab_list.clone(),
    };
    let accounts = store.borrow().config().accounts.clone();
    populate_account_rows(accounts, &row_ui);

    let ui = WorkspaceUi {
        store: Rc::clone(&store),
        browsers: Rc::clone(&browsers),
        account_list: account_list.clone(),
        status: status.clone(),
        window: window.clone(),
        tab_list: tab_list.clone(),
        theme_controller: Rc::clone(&theme_controller),
        theme_segments: theme_segments.clone(),
    };

    // Notification action: a background title-change notification
    // carries its account id as the action target, so clicking it
    // opens that account instead of just activating the app.
    {
        let store = Rc::clone(&store);
        let browsers = Rc::clone(&browsers);
        let status = status.clone();
        let account_list = account_list.clone();
        let tab_list = tab_list.clone();
        let window_for_action = window.clone();
        let action =
            gtk::gio::SimpleAction::new("open-account", Some(gtk::glib::VariantTy::STRING));
        action.connect_activate(move |_, parameter| {
            let Some(id) = parameter.and_then(|value| value.get::<String>()) else {
                return;
            };
            activate_account(&id, &store, &browsers, &status, &account_list);
            rebuild_tab_list(&tab_list, &browsers, &store, &status, &window_for_action);
            window_for_action.present();
        });
        app.add_action(&action);
    }

    {
        let store = Rc::clone(&store);
        let browsers = Rc::clone(&browsers);
        let status = status.clone();
        let account_list = account_list.clone();
        let window = window.clone();
        let tab_list = tab_list.clone();
        let group_filter = group_filter.clone();
        add_account_button.connect_clicked(move |_| {
            let number = store.borrow().config().accounts.len() + 1;
            let initial_name = format!("Muse {number}");
            let store_for_add = Rc::clone(&store);
            let browsers_for_add = Rc::clone(&browsers);
            let status_for_add = status.clone();
            let account_list_for_add = account_list.clone();
            let window_for_add = window.clone();
            let tab_list_for_add = tab_list.clone();
            let group_filter_for_add = group_filter.clone();
            prompt_new_account(&window, &initial_name, move |name, url, group, pinned| {
                let result = store_for_add.borrow_mut().add_account(name, url);
                match result {
                    Ok(account) => {
                        if let Some(group) = group {
                            let _ = store_for_add
                                .borrow_mut()
                                .set_group(&account.id, Some(group));
                        }
                        if pinned {
                            let _ = store_for_add.borrow_mut().set_pinned(&account.id, true);
                        }
                        append_account_row(
                            &RowUi {
                                list: account_list_for_add.clone(),
                                store: Rc::clone(&store_for_add),
                                browsers: Rc::clone(&browsers_for_add),
                                status: status_for_add.clone(),
                                window: window_for_add.clone(),
                                tab_list: tab_list_for_add.clone(),
                            },
                            account.clone(),
                        );
                        activate_account(
                            &account.id,
                            &store_for_add,
                            &browsers_for_add,
                            &status_for_add,
                            &account_list_for_add,
                        );
                        rebuild_tab_list(
                            &tab_list_for_add,
                            &browsers_for_add,
                            &store_for_add,
                            &status_for_add,
                            &window_for_add,
                        );
                        refresh_group_filter(&group_filter_for_add, &store_for_add);
                    }
                    Err(error) => {
                        status_for_add.set_text(&format!("Could not save account: {error}"));
                    }
                }
            });
        });
    }

    {
        let ui = ui.clone();
        export_button.connect_clicked(move |_| {
            let ui = ui.clone();
            let window = ui.window.clone();
            choose_folder(
                &window,
                "Choose backup destination",
                "Export here",
                move |parent_folder| {
                    ui.status.set_text("Exporting account backup…");
                    match ui.store.borrow().export_workspace(&parent_folder) {
                        Ok(path) => {
                            ui.status.set_text(&format!(
                                "Exported backup to {}. Keep it private: it contains login sessions.",
                                path.display()
                            ));
                            ui.status.set_tooltip_text(Some(&path.display().to_string()));
                        }
                        Err(error) => {
                            ui.status
                                .set_text(&format!("Could not export backup: {error}"));
                        }
                    }
                },
            );
        });
    }

    {
        let ui = ui.clone();
        import_button.connect_clicked(move |_| {
            let ui = ui.clone();
            let window = ui.window.clone();
            choose_folder(
                &window,
                "Choose MuseDesk backup folder",
                "Select",
                move |backup_path| {
                    let dialog = gtk::MessageDialog::builder()
                        .modal(true)
                        .transient_for(&ui.window)
                        .message_type(gtk::MessageType::Question)
                        .buttons(gtk::ButtonsType::None)
                        .text("Import backup?")
                        .secondary_text(format!(
                            "This replaces the current accounts and local browser profiles with the backup from {}.\nA copy of the current configuration is saved before importing.",
                            backup_path.display()
                        ))
                        .build();
                    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
                    dialog.add_button("Import backup", gtk::ResponseType::Other(1));
                    dialog.set_default_response(gtk::ResponseType::Cancel);

                    let ui = ui.clone();
                    dialog.connect_response(move |dialog, response| {
                        dialog.close();
                        if response == gtk::ResponseType::Other(1) {
                            import_workspace_from(backup_path.clone(), &ui);
                        }
                    });
                    dialog.present();
                },
            );
        });
    }

    {
        let browsers = Rc::clone(&browsers);
        find_entry.connect_activate(move |entry| {
            browsers.borrow().find_in_page(entry.text().as_ref());
        });
    }

    {
        let browsers = Rc::clone(&browsers);
        find_next_button.connect_clicked(move |_| {
            browsers.borrow().find_next();
        });
    }

    {
        let browsers = Rc::clone(&browsers);
        find_prev_button.connect_clicked(move |_| {
            browsers.borrow().find_previous();
        });
    }

    {
        let browsers = Rc::clone(&browsers);
        let find_bar = find_bar.clone();
        find_close_button.connect_clicked(move |_| {
            browsers.borrow().find_finish();
            find_bar.set_visible(false);
        });
    }

    refresh_group_filter(&group_filter, &store);
    refresh_split_right(&split_right_combo, &store);
    {
        let store = Rc::clone(&store);
        let status = status.clone();
        let ui = ui.clone();
        let split_paned = split_paned.clone();
        let combo = split_right_combo.clone();
        combo.connect_changed(move |combo| {
            let Some(right_id) = combo.active_id().map(|id| id.to_string()) else {
                return;
            };
            let mut split = store.borrow().config().split.clone();
            split.right_account_id = Some(right_id);
            if let Err(error) = store.borrow_mut().set_split(split) {
                status.set_text(&format!("Could not save split account: {error}"));
                return;
            }
            if store.borrow().config().split.enabled {
                apply_split(&ui, true, &split_paned);
            }
        });
    }
    {
        let store = Rc::clone(&store);
        let browsers = Rc::clone(&browsers);
        let status = status.clone();
        let account_list = account_list.clone();
        let window = window.clone();
        let tab_list = tab_list.clone();
        group_filter.connect_selected_notify(move |dropdown| {
            let filter = dropdown
                .selected_item()
                .and_then(|item| item.downcast::<gtk::StringObject>().ok())
                .map(|item| item.string().to_string())
                .filter(|text| text != "All groups");
            if let Err(error) = store.borrow_mut().set_group_filter(filter) {
                status.set_text(&format!("Could not save group filter: {error}"));
                return;
            }
            let accounts = store.borrow().visible_accounts();
            populate_account_rows(
                accounts,
                &RowUi {
                    list: account_list.clone(),
                    store: Rc::clone(&store),
                    browsers: Rc::clone(&browsers),
                    status: status.clone(),
                    window: window.clone(),
                    tab_list: tab_list.clone(),
                },
            );
        });
    }

    {
        let ui = ui.clone();
        let split_toggle = split_toggle.clone();
        let split_scale = split_scale.clone();
        let secondary_box = secondary_box.clone();
        let split_paned = split_paned.clone();
        split_toggle.connect_clicked(move |button| {
            let enabled = button.is_active();
            button.set_label(if enabled { "Split: On" } else { "Split: Off" });
            split_scale.set_sensitive(enabled);
            secondary_box.set_visible(enabled);
            apply_split(&ui, enabled, &split_paned);
        });
    }

    {
        let split_paned = split_paned.clone();
        let store = Rc::clone(&store);
        let status = status.clone();
        let ui = ui.clone();
        split_scale.connect_value_changed(move |scale| {
            let ratio = scale.value() / 100.0;
            let mut split = store.borrow().config().split.clone();
            split.set_ratio(ratio);
            if let Err(error) = store.borrow_mut().set_split(split) {
                status.set_text(&format!("Could not save split ratio: {error}"));
                return;
            }
            position_split(&split_paned, ratio);
            let _ = &ui;
        });
    }

    // Restore a saved split view.
    {
        let saved_split = store.borrow().config().split.clone();
        if saved_split.enabled {
            split_toggle.set_active(true);
            split_toggle.set_label("Split: On");
            split_scale.set_sensitive(true);
            split_scale.set_value(saved_split.ratio * 100.0);
            secondary_box.set_visible(true);
        }
    }

    {
        let ui = ui.clone();
        hibernate_group_button.connect_clicked(move |_| {
            match selected_group_for_hibernation(&ui) {
                Some(group) => hibernate_group(&ui, &group),
                None => ui
                    .status
                    .set_text("No group to hibernate: add a group to an account first."),
            }
        });
    }

    {
        let ui = ui.clone();
        wake_group_button.connect_clicked(move |_| match selected_group_for_hibernation(&ui) {
            Some(group) => wake_group(&ui, &group),
            None => ui.status.set_text("No group to wake."),
        });
    }

    {
        let ui = ui.clone();
        cards_button.connect_clicked(move |_| {
            show_context_cards_dialog(&ui);
        });
    }

    {
        let ui = ui.clone();
        broadcast_button.connect_clicked(move |_| {
            show_broadcast_dialog(&ui);
        });
    }

    {
        let ui = ui.clone();
        downloads_history_button.connect_clicked(move |_| {
            show_downloads_dialog(&ui);
        });
    }

    {
        let ui = ui.clone();
        let history = Rc::clone(&status_history);
        activity_button.connect_clicked(move |_| {
            show_activity_dialog(&ui, &history);
        });
    }

    {
        let ui = ui.clone();
        let window = window.clone();
        downloads_button.connect_clicked(move |_| {
            let ui = ui.clone();
            choose_folder(
                &window,
                "Choose download folder",
                "Use this folder",
                move |folder| {
                    if let Err(error) = ui
                        .store
                        .borrow_mut()
                        .set_download_dir(folder.to_string_lossy().into_owned())
                    {
                        ui.status
                            .set_text(&format!("Could not save download folder: {error}"));
                        return;
                    }
                    ui.browsers.borrow_mut().set_download_dir(folder.clone());
                    let last = ui
                        .browsers
                        .borrow()
                        .last_download()
                        .map(|path| format!(" Last download: {}.", path.display()))
                        .unwrap_or_default();
                    ui.status.set_text(&format!(
                        "Download folder set to {}.{last}",
                        folder.display()
                    ));
                },
            );
        });
    }

    // Keyboard shortcuts: the header-free way to drive the
    // browser. Ctrl+F find, Ctrl+T new tab, Ctrl+W close tab,
    // Ctrl+Tab / Ctrl+Shift+Tab cycle tabs, Ctrl+plus/minus/0
    // zoom, Alt+Left/Right back/forward, Ctrl+R reload, Esc
    // closes the find overlay, or the Tools panel if it is open.
    {
        let browsers = Rc::clone(&browsers);
        let store = Rc::clone(&store);
        let status = status.clone();
        let window_clone = window.clone();
        let tab_list = tab_list.clone();
        let tools_button = tools_button.clone();
        let tools_state = Rc::clone(&tools_state);
        let find_bar = find_bar.clone();
        let find_entry = find_entry.clone();
        let key_controller = gtk::EventControllerKey::new();
        key_controller.connect_key_pressed(move |_, keyval, _, modifier| {
            let ctrl = modifier.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let alt = modifier.contains(gtk::gdk::ModifierType::ALT_MASK);
            let shift = modifier.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            if alt && !ctrl {
                match keyval {
                    gtk::gdk::Key::Left => {
                        if let Some(view) = browsers.borrow().active_view() {
                            view.go_back();
                        }
                        return gtk::glib::Propagation::Stop;
                    }
                    gtk::gdk::Key::Right => {
                        if let Some(view) = browsers.borrow().active_view() {
                            view.go_forward();
                        }
                        return gtk::glib::Propagation::Stop;
                    }
                    _ => return gtk::glib::Propagation::Proceed,
                }
            }
            if !ctrl {
                if keyval == gtk::gdk::Key::Escape && find_bar.is_visible() {
                    browsers.borrow().find_finish();
                    find_bar.set_visible(false);
                    return gtk::glib::Propagation::Stop;
                }
                if keyval == gtk::gdk::Key::Escape && tools_state.borrow().is_open() {
                    // set_active(false) fires the button's toggled
                    // handler, which toggles the panel state shut.
                    tools_button.set_active(false);
                    return gtk::glib::Propagation::Stop;
                }
                return gtk::glib::Propagation::Proceed;
            }
            match keyval {
                gtk::gdk::Key::f => {
                    find_bar.set_visible(true);
                    find_entry.grab_focus();
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::t => {
                    new_tab_for_active_account(
                        &browsers,
                        &store,
                        &status,
                        &tab_list,
                        &window_clone,
                    );
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::w => {
                    close_active_tab(&browsers, &tab_list, &store, &status, &window_clone);
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::Tab => {
                    let Some(account_id) = browsers.borrow().active_account_id().map(str::to_owned)
                    else {
                        return gtk::glib::Propagation::Proceed;
                    };
                    if browsers.borrow_mut().cycle_tab(&account_id, !shift) {
                        rebuild_tab_list(&tab_list, &browsers, &store, &status, &window_clone);
                    }
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::r => {
                    if let Some(view) = browsers.borrow().active_view() {
                        view.reload();
                    }
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::plus | gtk::gdk::Key::equal => {
                    browsers.borrow().zoom_active_by(0.1);
                    persist_active_zoom(&browsers, &store, &status);
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::minus => {
                    browsers.borrow().zoom_active_by(-0.1);
                    persist_active_zoom(&browsers, &store, &status);
                    gtk::glib::Propagation::Stop
                }
                gtk::gdk::Key::_0 => {
                    browsers.borrow().zoom_active(1.0);
                    persist_active_zoom(&browsers, &store, &status);
                    gtk::glib::Propagation::Stop
                }
                _ => gtk::glib::Propagation::Proceed,
            }
        });
        window.add_controller(key_controller);
    }

    // Persist tabs on close, so a quit always saves the tab list
    // even when no tab change happened in this session.
    {
        let store = Rc::clone(&store);
        let browsers = Rc::clone(&browsers);
        let status = status.clone();
        window.connect_close_request(move |_| {
            persist_tabs(&store, &browsers, &status);
            gtk::glib::Propagation::Proceed
        });
    }

    let initial_account_id = {
        let store = store.borrow();
        store.config().active_account_id.clone().or_else(|| {
            store
                .config()
                .accounts
                .first()
                .map(|account| account.id.clone())
        })
    };
    if let Some(account_id) = initial_account_id {
        let hibernated = {
            let config = store.borrow().config().clone();
            config
                .accounts
                .iter()
                .find(|account| account.id == account_id)
                .and_then(|account| account.group.clone())
                .is_some_and(|group| config.hibernated_groups.contains(&group))
        };
        if hibernated {
            browsers.borrow_mut().show_empty();
            status.set_text("This account's group is hibernated. Use Wake group to open it.");
        } else {
            // Restore the saved tabs for this account first: the
            // registry recreates them with their original ids,
            // titles and URLs instead of opening one fresh tab.
            let (account, roots, saved, active_tab) = {
                let config = store.borrow().config().clone();
                (
                    config
                        .accounts
                        .iter()
                        .find(|account| account.id == account_id)
                        .cloned(),
                    store.borrow().profile_roots().clone(),
                    config
                        .saved_tabs
                        .iter()
                        .filter(|tab| tab.account_id == account_id)
                        .cloned()
                        .collect::<Vec<_>>(),
                    config.active_tab_by_account.get(&account_id).cloned(),
                )
            };
            if let Some(account) = account {
                if saved.is_empty() {
                    activate_account(&account_id, &store, &browsers, &status, &account_list);
                } else if let Err(error) = browsers.borrow_mut().restore_tabs(
                    &account,
                    &roots,
                    &status,
                    &saved,
                    active_tab.as_deref(),
                ) {
                    status.set_text(&format!("Could not restore tabs: {error}"));
                    activate_account(&account_id, &store, &browsers, &status, &account_list);
                } else {
                    sync_active_account_button(&account_list, &account_id);
                    status.set_text(&format!("{} · isolated profile", account.name));
                    let _ = store.borrow_mut().set_active_account(&account_id);
                }
            }
        }
        rebuild_tab_list(&tab_list, &browsers, &store, &status, &window);
        if store.borrow().config().split.enabled {
            apply_split(&ui, true, &split_paned);
        }
    }

    if let Some(notice) = store.borrow().recovery_notice().map(str::to_owned) {
        status.set_text(
            "Configuration recovered with defaults; see status tooltip for backup details.",
        );
        status.set_tooltip_text(Some(&notice));
    }

    window.present();

    // Test-only hook for headless screenshots: open the Add
    // Account dialog on startup when MUSEDESK_DEBUG_SHOW_ADD_ACCOUNT
    // is set. It only emits the same click the user would make.
    if std::env::var_os("MUSEDESK_DEBUG_SHOW_ADD_ACCOUNT").is_some() {
        add_account_button.emit_clicked();
    }
    // Test-only hook for headless screenshots: open the Tools
    // panel on startup when MUSEDESK_DEBUG_SHOW_TOOLS is set.
    if std::env::var_os("MUSEDESK_DEBUG_SHOW_TOOLS").is_some() {
        tools_button.set_active(true);
    }
    if std::env::var_os("MUSEDESK_DEBUG_SHOW_DOWNLOADS").is_some() {
        downloads_history_button.emit_clicked();
    }
    // Rename dialog on startup when MUSEDESK_DEBUG_SHOW_RENAME is
    // set: opens the rename dialog for the active account with its
    // current name and note prefilled, exactly as the ⋯ menu does.
    if std::env::var_os("MUSEDESK_DEBUG_SHOW_RENAME").is_some() {
        if let Some(active_id) = ui.browsers.borrow().active_account_id().map(str::to_owned) {
            if let Some(account) = ui
                .store
                .borrow()
                .config()
                .accounts
                .iter()
                .find(|account| account.id == active_id)
                .cloned()
            {
                let window = ui.window.clone();
                let store = Rc::clone(&ui.store);
                let account_id = account.id.clone();
                let account_note = account.note.clone();
                prompt_account_name(
                    &window,
                    "Rename account",
                    "Save",
                    &account.name,
                    &account.note,
                    move |name, note| {
                        let result = store.borrow_mut().rename_account(&account_id, &name);
                        if result.is_ok() && note != account_note {
                            let _ = store.borrow_mut().set_note(&account_id, &note);
                        }
                    },
                );
            }
        }
    }

    // The split separator position depends on the paned widget's
    // allocated width, which is only known once the window is shown.
    {
        let split_paned = split_paned.clone();
        let store = Rc::clone(&store);
        gtk::glib::idle_add_local_once(move || {
            if store.borrow().config().split.enabled {
                let ratio = store.borrow().config().split.ratio;
                position_split(&split_paned, ratio);
            }
        });
    }
}

fn build_theme_selector(
    store: &Rc<RefCell<ConfigStore>>,
    theme_controller: &Rc<ThemeController>,
    status: &gtk::Label,
) -> (gtk::Box, gtk::Box) {
    let section = gtk::Box::new(gtk::Orientation::Vertical, 8);
    section.add_css_class("theme-section");

    let label = gtk::Label::new(Some("Appearance"));
    label.set_xalign(0.0);
    label.add_css_class("section-label");
    section.append(&label);

    let segmented = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    segmented.set_homogeneous(true);
    segmented.add_css_class("segmented");

    let current = theme_controller.preference();
    let mut previous: Option<gtk::ToggleButton> = None;
    for preference in ThemePreference::ALL {
        let button = gtk::ToggleButton::with_label(theme_label(preference));
        button.set_widget_name(preference.key());
        button.set_hexpand(true);
        button.add_css_class("segment-button");
        button.set_tooltip_text(Some(theme_tooltip(preference)));
        if let Some(previous) = &previous {
            button.set_group(Some(previous));
        }
        if preference == current {
            button.set_active(true);
        }

        let store = Rc::clone(store);
        let theme_controller = Rc::clone(theme_controller);
        let status = status.clone();
        let segments = segmented.clone();
        button.connect_clicked(move |button| {
            if !button.is_active() {
                button.set_active(true);
            }
            if std::env::var_os("MUSEDESK_DEBUG_THEME").is_some() {
                eprintln!(
                    "DEBUG click pref={:?} active={}",
                    preference,
                    button.is_active()
                );
            }
            match store.borrow_mut().set_theme(preference) {
                Ok(()) => {
                    let controller = Rc::clone(&theme_controller);
                    gtk::glib::idle_add_local_once(move || {
                        controller.set_preference(preference);
                    });
                    if std::env::var_os("MUSEDESK_DEBUG_THEME").is_some() {
                        eprintln!("DEBUG set_preference scheduled {:?}", preference);
                    }
                }
                Err(error) => {
                    status.set_text(&format!("Could not save theme preference: {error}"));
                    let saved = store.borrow().config().theme;
                    sync_theme_buttons(&segments, saved);
                }
            }
        });

        segmented.append(&button);
        previous = Some(button);
    }

    section.append(&segmented);
    (section, segmented)
}

fn sync_theme_buttons(segments: &gtk::Box, preference: ThemePreference) {
    let mut child = segments.first_child();
    while let Some(widget) = child {
        if let Some(button) = widget.downcast_ref::<gtk::ToggleButton>() {
            button.set_active(button.widget_name().as_str() == preference.key());
        }
        child = widget.next_sibling();
    }
}

fn theme_label(preference: ThemePreference) -> &'static str {
    match preference {
        ThemePreference::Light => "Light",
        ThemePreference::Dark => "Dark",
        ThemePreference::System => "System",
    }
}

fn theme_tooltip(preference: ThemePreference) -> &'static str {
    match preference {
        ThemePreference::Light => "Always use the light glass appearance",
        ThemePreference::Dark => "Always use the dark glass appearance",
        ThemePreference::System => "Follow the desktop color scheme",
    }
}

#[derive(Clone)]
struct WorkspaceUi {
    store: Rc<RefCell<ConfigStore>>,
    browsers: Rc<RefCell<BrowserRegistry>>,
    account_list: gtk::Box,
    status: gtk::Label,
    window: gtk::ApplicationWindow,
    tab_list: gtk::Box,
    theme_controller: Rc<ThemeController>,
    theme_segments: gtk::Box,
}

/// The UI context shared by every account row. Grouping the eight
/// values that used to be separate function arguments keeps the row
/// helpers readable and lets clippy's argument-count lint stay on.
#[derive(Clone)]
struct RowUi {
    list: gtk::Box,
    store: Rc<RefCell<ConfigStore>>,
    browsers: Rc<RefCell<BrowserRegistry>>,
    status: gtk::Label,
    window: gtk::ApplicationWindow,
    tab_list: gtk::Box,
}

fn append_account_row(row_ui: &RowUi, account: model::Account) {
    let list = row_ui.list.clone();
    let store = Rc::clone(&row_ui.store);
    let browsers = Rc::clone(&row_ui.browsers);
    let status = row_ui.status.clone();
    let window = row_ui.window.clone();
    let tab_list = row_ui.tab_list.clone();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.set_widget_name(&account.id);
    row.add_css_class("account-row");

    let button = gtk::Button::new();
    button.set_hexpand(true);
    button.set_halign(gtk::Align::Fill);
    let tooltip = match &account.group {
        Some(group) => format!("{}\n{}\nGroup: {group}", account.name, account.url),
        None => format!("{}\n{}", account.name, account.url),
    };
    button.set_tooltip_text(Some(&tooltip));
    button.add_css_class("account-button");
    // Avatar initial, name (ellipsized, never squeezed by action
    // buttons), pin badge and an isolated-profile dot.
    let initial = account
        .name
        .chars()
        .find(|ch| !ch.is_whitespace())
        .map(|ch| ch.to_uppercase().collect::<String>())
        .unwrap_or_else(|| "M".to_owned());
    let avatar = gtk::Label::new(Some(&initial));
    avatar.set_halign(gtk::Align::Center);
    avatar.set_valign(gtk::Align::Center);
    avatar.add_css_class("account-avatar");
    let label = gtk::Label::new(Some(&account.name));
    label.set_widget_name("account-name-label");
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_max_width_chars(20);
    let name_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    name_box.append(&avatar);
    name_box.append(&label);
    if account.pinned {
        let pin_badge = gtk::Label::new(Some("📌"));
        pin_badge.set_tooltip_text(Some("Pinned account"));
        pin_badge.add_css_class("account-pin");
        name_box.append(&pin_badge);
    }
    if account.muted {
        let mute_badge = gtk::Label::new(Some("🔇"));
        mute_badge.set_tooltip_text(Some("Muted account"));
        mute_badge.add_css_class("account-pin");
        name_box.append(&mute_badge);
    }
    if account.group.as_deref().is_some_and(|group| {
        row_ui
            .store
            .borrow()
            .config()
            .hibernated_groups
            .contains(&group.to_owned())
    }) {
        let hibernate_badge = gtk::Label::new(Some("💤"));
        hibernate_badge.set_tooltip_text(Some("Group hibernated — views closed, tabs saved"));
        hibernate_badge.add_css_class("account-pin");
        name_box.append(&hibernate_badge);
    }
    let status_dot = gtk::Label::new(Some("●"));
    status_dot.set_tooltip_text(Some("Isolated profile"));
    status_dot.add_css_class("status-dot");
    name_box.append(&status_dot);
    button.set_child(Some(&name_box));

    let account_id = account.id.clone();
    let list_for_click = list.clone();
    let button_store = Rc::clone(&store);
    let button_browsers = Rc::clone(&browsers);
    let button_status = status.clone();
    let button_window = window.clone();
    let button_tab_list = tab_list.clone();
    button.connect_clicked(move |_| {
        activate_account(
            &account_id,
            &button_store,
            &button_browsers,
            &button_status,
            &list_for_click,
        );
        rebuild_tab_list(
            &button_tab_list,
            &button_browsers,
            &button_store,
            &button_status,
            &button_window,
        );
    });

    // One ⋯ menu per account instead of six crowded icon buttons.
    let menu_button = gtk::Button::with_label("⋯");
    menu_button.set_tooltip_text(Some("Account actions"));
    menu_button.add_css_class("account-menu-button");
    menu_button.set_valign(gtk::Align::Center);

    let menu_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    menu_box.set_margin_top(6);
    menu_box.set_margin_bottom(6);
    menu_box.set_margin_start(6);
    menu_box.set_margin_end(6);
    let menu_header = gtk::Label::new(Some(&account.name));
    menu_header.set_xalign(0.0);
    menu_header.add_css_class("section-label");
    menu_box.append(&menu_header);

    let popover = gtk::Popover::builder().child(&menu_box).build();
    popover.set_parent(&menu_button);
    let popover_for_menu = popover.clone();
    menu_button.connect_clicked(move |_| {
        popover_for_menu.popup();
    });

    let edit_button = gtk::Button::with_label("Rename…");
    edit_button.set_tooltip_text(Some("Rename account"));
    edit_button.add_css_class("menu-item-button");
    left_align_button_label(&edit_button);
    let popover_for_edit = popover.clone();
    edit_button.connect_clicked(move |_| popover_for_edit.popdown());

    let edit_account_id = account.id.clone();
    let edit_account_name = account.name.clone();
    let edit_account_note = account.note.clone();
    let edit_list = list.clone();
    let edit_window = window.clone();
    let edit_store = Rc::clone(&store);
    let edit_browsers = Rc::clone(&browsers);
    let edit_status = status.clone();
    edit_button.connect_clicked(move |_| {
        let store = Rc::clone(&edit_store);
        let browsers = Rc::clone(&edit_browsers);
        let status = edit_status.clone();
        let list = edit_list.clone();
        let window = edit_window.clone();
        let account_id = edit_account_id.clone();
        let account_name = edit_account_name.clone();
        let account_note = edit_account_note.clone();
        let account_note_for_closure = account_note.clone();
        prompt_account_name(
            &window,
            "Rename account",
            "Save",
            &account_name,
            &account_note,
            move |name, note| {
                let result = store.borrow_mut().rename_account(&account_id, &name);
                if result.is_ok() && note != account_note_for_closure {
                    let _ = store.borrow_mut().set_note(&account_id, &note);
                }
                match result {
                    Ok(account) => {
                        update_account_row_name(&list, &account.id, &account.name);
                        if browsers.borrow().active_account_id() == Some(account.id.as_str()) {
                            status.set_text(&format!("{} · isolated profile", account.name));
                        } else {
                            status.set_text(&format!("Renamed account to {}.", account.name));
                        }
                    }
                    Err(error) => {
                        status.set_text(&format!("Could not rename account: {error}"));
                    }
                }
            },
        );
    });

    let delete_button = gtk::Button::with_label("Delete…");
    delete_button.set_tooltip_text(Some("Delete account"));
    delete_button.add_css_class("menu-item-button");
    left_align_button_label(&delete_button);
    let popover_for_delete = popover.clone();
    delete_button.connect_clicked(move |_| popover_for_delete.popdown());

    let delete_account_id = account.id.clone();
    let delete_account_name = account.name.clone();
    let delete_window = window.clone();
    let delete_list = list.clone();
    let delete_store = Rc::clone(&store);
    let delete_browsers = Rc::clone(&browsers);
    let delete_status = status.clone();
    let delete_tab_list = tab_list.clone();
    delete_button.connect_clicked(move |_| {
        let dialog = gtk::MessageDialog::builder()
            .modal(true)
            .transient_for(&delete_window)
            .message_type(gtk::MessageType::Question)
            .buttons(gtk::ButtonsType::None)
            .text(format!("Delete “{}”?", delete_account_name))
            .secondary_text(
                "The account and its local browser profile — cookies, logins, cache, and site storage — will be permanently removed from this laptop.",
            )
            .build();
        dialog.add_button("Cancel", gtk::ResponseType::Cancel);
        dialog.add_button("Delete account", gtk::ResponseType::Other(1));
        dialog.set_default_response(gtk::ResponseType::Cancel);

        let store = Rc::clone(&delete_store);
        let browsers = Rc::clone(&delete_browsers);
        let status = delete_status.clone();
        let list = delete_list.clone();
        let account_id = delete_account_id.clone();
        let delete_tab_list = delete_tab_list.clone();
        let delete_window_for_tabs = delete_window.clone();
        dialog.connect_response(move |dialog, response| {
            dialog.close();
            if response == gtk::ResponseType::Other(1) {
                delete_account(
                    &account_id,
                    &store,
                    &browsers,
                    &list,
                    &status,
                );
                rebuild_tab_list(
                    &delete_tab_list,
                    &browsers,
                    &store,
                    &status,
                    &delete_window_for_tabs,
                );
            }
        });
        dialog.present();
    });

    // Pin toggle.
    let pin_button = gtk::Button::with_label(if account.pinned {
        "Unpin account"
    } else {
        "Pin account"
    });
    pin_button.set_tooltip_text(Some(if account.pinned {
        "Unpin account"
    } else {
        "Pin account"
    }));
    pin_button.add_css_class("menu-item-button");
    left_align_button_label(&pin_button);
    let popover_for_pin = popover.clone();
    pin_button.connect_clicked(move |_| popover_for_pin.popdown());
    {
        let row_ui_for_pin = row_ui.clone();
        let store = Rc::clone(&store);
        let status = status.clone();
        let account_id = account.id.clone();
        let pinned = account.pinned;
        pin_button.connect_clicked(move |_| {
            match store.borrow_mut().set_pinned(&account_id, !pinned) {
                Ok(_) => repopulate_rows(&row_ui_for_pin),
                Err(error) => status.set_text(&format!("Could not pin account: {error}")),
            }
        });
    }

    // Reorder: move up / down within the stored order.
    let up_button = gtk::Button::with_label("Move up");
    up_button.set_tooltip_text(Some("Move account up"));
    up_button.add_css_class("menu-item-button");
    left_align_button_label(&up_button);
    let down_button = gtk::Button::with_label("Move down");
    down_button.set_tooltip_text(Some("Move account down"));
    down_button.add_css_class("menu-item-button");
    left_align_button_label(&down_button);
    for (button, delta) in [(up_button.clone(), -1isize), (down_button.clone(), 1isize)] {
        let popover_for_move = popover.clone();
        button.connect_clicked(move |_| popover_for_move.popdown());
        let row_ui_for_move = row_ui.clone();
        let store = Rc::clone(&store);
        let status = status.clone();
        let account_id = account.id.clone();
        button.connect_clicked(move |_| {
            let index = store
                .borrow()
                .config()
                .accounts
                .iter()
                .position(|account| account.id == account_id);
            let Some(index) = index else { return };
            let target = index
                .saturating_add_signed(delta)
                .min(store.borrow().config().accounts.len().saturating_sub(1));
            if target == index {
                return;
            }
            match store.borrow_mut().move_account(&account_id, target) {
                Ok(()) => repopulate_rows(&row_ui_for_move),
                Err(error) => status.set_text(&format!("Could not move account: {error}")),
            }
        });
    }

    // Per-account proxy settings.
    let proxy_button = gtk::Button::with_label("Proxy settings…");
    proxy_button.set_tooltip_text(Some("Proxy settings for this account"));
    proxy_button.add_css_class("menu-item-button");
    left_align_button_label(&proxy_button);
    let popover_for_proxy = popover.clone();
    proxy_button.connect_clicked(move |_| popover_for_proxy.popdown());
    {
        let store = Rc::clone(&store);
        let browsers = Rc::clone(&browsers);
        let status = status.clone();
        let window = window.clone();
        let account_id = account.id.clone();
        let account_name = account.name.clone();
        let current_proxy = account.proxy_url.clone();
        proxy_button.connect_clicked(move |_| {
            show_proxy_dialog(
                &window,
                &store,
                &browsers,
                &status,
                &account_id,
                &account_name,
                &current_proxy,
            );
        });
    }

    // Mute toggle: applies to every live view of the account
    // and persists, so a muted account stays muted on restart.
    let mute_button = gtk::Button::with_label(if account.muted {
        "Unmute account"
    } else {
        "Mute account"
    });
    mute_button.set_tooltip_text(Some("Mute or unmute this account's audio"));
    mute_button.add_css_class("menu-item-button");
    left_align_button_label(&mute_button);
    let popover_for_mute = popover.clone();
    mute_button.connect_clicked(move |_| popover_for_mute.popdown());
    {
        let row_ui_for_mute = row_ui.clone();
        let store = Rc::clone(&store);
        let browsers = Rc::clone(&browsers);
        let status = status.clone();
        let account_id = account.id.clone();
        let muted = account.muted;
        mute_button.connect_clicked(move |_| {
            match store.borrow_mut().set_muted(&account_id, !muted) {
                Ok(_) => {
                    browsers.borrow().set_muted_for_account(&account_id, !muted);
                    status.set_text(if !muted {
                        "Account muted."
                    } else {
                        "Account unmuted."
                    });
                    repopulate_rows(&row_ui_for_mute);
                }
                Err(error) => status.set_text(&format!("Could not mute account: {error}")),
            }
        });
    }

    menu_box.append(&edit_button);
    menu_box.append(&proxy_button);
    menu_box.append(&mute_button);
    menu_box.append(&up_button);
    menu_box.append(&down_button);
    menu_box.append(&pin_button);
    menu_box.append(&delete_button);
    row.append(&button);
    row.append(&menu_button);
    list.append(&row);
}

fn repopulate_rows(row_ui: &RowUi) {
    let accounts = row_ui.store.borrow().visible_accounts();
    populate_account_rows(accounts, row_ui);
}

fn populate_account_rows(accounts: Vec<model::Account>, row_ui: &RowUi) {
    clear_container(&row_ui.list);
    if accounts.is_empty() {
        let placeholder = gtk::Label::new(Some(
            "No accounts yet.\nAdd your first account to open its private browser session.",
        ));
        placeholder.set_wrap(true);
        placeholder.set_justify(gtk::Justification::Center);
        placeholder.set_max_width_chars(28);
        placeholder.add_css_class("empty-state");
        row_ui.list.append(&placeholder);
        return;
    }
    for account in accounts {
        append_account_row(row_ui, account);
    }
}

fn clear_container(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

/// Left-align a menu button's label so ⋯-menu items read like
/// menu rows instead of centred buttons.
fn left_align_button_label(button: &gtk::Button) {
    if let Some(label) = button
        .child()
        .and_then(|child| child.downcast::<gtk::Label>().ok())
    {
        label.set_xalign(0.0);
        label.set_hexpand(true);
    }
}

fn update_account_row_name(list: &gtk::Box, id: &str, name: &str) {
    let Some(row) = find_account_row(list, id) else {
        return;
    };
    let Some(row) = row.downcast_ref::<gtk::Box>() else {
        return;
    };
    let Some(button) = row
        .first_child()
        .and_then(|child| child.downcast::<gtk::Button>().ok())
    else {
        return;
    };
    button.set_tooltip_text(Some(name));
    // The account button's child is now a Box (avatar + name +
    // badges); find the name label by widget name.
    if let Some(name_box) = button
        .child()
        .and_then(|child| child.downcast::<gtk::Box>().ok())
    {
        let mut child = name_box.first_child();
        while let Some(widget) = child {
            if widget.widget_name().as_str() == "account-name-label" {
                if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                    label.set_text(name);
                }
                break;
            }
            child = widget.next_sibling();
        }
    }
}

fn prompt_account_name<F>(
    window: &gtk::ApplicationWindow,
    title: &str,
    accept_label: &str,
    initial_name: &str,
    initial_note: &str,
    on_accept: F,
) where
    F: Fn(String, String) + 'static,
{
    let dialog = gtk::Dialog::builder()
        .title(title)
        .modal(true)
        .transient_for(window)
        .default_width(380)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let label = gtk::Label::new(Some("Account name"));
    label.set_xalign(0.0);
    label.add_css_class("section-label");
    let entry = gtk::Entry::new();
    entry.set_text(initial_name);
    entry.set_activates_default(true);
    entry.set_max_length(80);
    let note_label = gtk::Label::new(Some("Note (optional)"));
    note_label.set_xalign(0.0);
    note_label.add_css_class("section-label");
    let note_entry = gtk::Entry::new();
    note_entry.set_text(initial_note);
    note_entry.set_placeholder_text(Some("for example: work login, do not share"));
    note_entry.set_max_length(500);
    let error_label = gtk::Label::new(None);
    error_label.set_xalign(0.0);
    error_label.add_css_class("form-error");

    content.append(&label);
    content.append(&entry);
    content.append(&note_label);
    content.append(&note_entry);
    content.append(&error_label);

    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button(accept_label, gtk::ResponseType::Other(1));
    dialog.set_default_response(gtk::ResponseType::Other(1));
    let entry_for_response = entry.clone();
    let note_for_response = note_entry.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Other(1) {
            let name = entry_for_response.text().trim().to_owned();
            if name.is_empty() {
                error_label.set_text("Account name cannot be empty.");
                return;
            }
            let note = note_for_response.text().trim().to_owned();
            dialog.close();
            on_accept(name, note);
        } else {
            dialog.close();
        }
    });
    dialog.present();
    entry.grab_focus();
}

fn choose_folder<F>(
    window: &gtk::ApplicationWindow,
    title: &str,
    accept_label: &str,
    on_selected: F,
) where
    F: Fn(PathBuf) + 'static,
{
    let chooser = gtk::FileChooserNative::new(
        Some(title),
        Some(window),
        gtk::FileChooserAction::SelectFolder,
        Some(accept_label),
        Some("Cancel"),
    );
    chooser.set_modal(true);
    chooser.connect_response(move |chooser, response| {
        if response == gtk::ResponseType::Accept {
            if let Some(folder) = chooser.file().and_then(|file| file.path()) {
                on_selected(folder);
            }
        }
        chooser.hide();
    });
    chooser.show();
}

fn download_dir_from_config(store: &Rc<RefCell<ConfigStore>>) -> Option<PathBuf> {
    let dir = store.borrow().config().download_dir.clone();
    if dir.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(dir))
    }
}

fn refresh_group_filter(dropdown: &gtk::DropDown, store: &Rc<RefCell<ConfigStore>>) {
    let mut items: Vec<&str> = vec!["All groups"];
    let groups = store.borrow().groups();
    items.extend(groups.iter().map(String::as_str));
    dropdown.set_model(Some(&gtk::StringList::new(&items)));
    let selected = match &store.borrow().config().group_filter {
        Some(filter) => items.iter().position(|item| item == filter).unwrap_or(0) as u32,
        None => 0,
    };
    dropdown.set_selected(selected);
}

/// Rebuild the split right-pane picker from the current accounts.
/// The saved right account is selected when it still exists and
/// is not the active (left) account.
fn refresh_split_right(combo: &gtk::ComboBoxText, store: &Rc<RefCell<ConfigStore>>) {
    combo.remove_all();
    let config = store.borrow().config().clone();
    for account in &config.accounts {
        combo.append(Some(&account.id), &account.name);
    }
    let preferred = config.split.right_account_id.as_deref().unwrap_or("");
    let selected = config
        .accounts
        .iter()
        .find(|account| {
            account.id == preferred && Some(&account.id) != config.active_account_id.as_ref()
        })
        .map(|account| account.id.clone())
        .or_else(|| {
            config
                .accounts
                .iter()
                .find(|account| Some(&account.id) != config.active_account_id.as_ref())
                .map(|account| account.id.clone())
        });
    if let Some(id) = selected {
        combo.set_active_id(Some(&id));
    } else {
        combo.set_active(None);
    }
}

fn persist_active_zoom(
    browsers: &Rc<RefCell<BrowserRegistry>>,
    store: &Rc<RefCell<ConfigStore>>,
    status: &gtk::Label,
) {
    let Some(account_id) = browsers.borrow().active_account_id().map(str::to_owned) else {
        return;
    };
    let Some(zoom) = browsers.borrow().active_zoom() else {
        return;
    };
    if let Err(error) = store.borrow_mut().set_zoom(&account_id, zoom) {
        status.set_text(&format!("Zoom changed, but could not be saved: {error}"));
    }
}

/// Hibernate every account in a group, safely: accounts that
/// are loading a page or downloading are skipped and named in
/// the status, never force-closed. Hibernated accounts keep
/// their saved tabs and wake from them.
fn hibernate_group(ui: &WorkspaceUi, group: &str) {
    let accounts: Vec<model::Account> = ui
        .store
        .borrow()
        .config()
        .accounts
        .iter()
        .filter(|account| account.group.as_deref() == Some(group))
        .cloned()
        .collect();
    if accounts.is_empty() {
        ui.status
            .set_text("No accounts in this group to hibernate.");
        return;
    }
    let mut hibernated = 0;
    let mut busy: Vec<String> = Vec::new();
    for account in &accounts {
        match ui.browsers.borrow_mut().hibernate_account(&account.id) {
            Ok(true) => hibernated += 1,
            Ok(false) => {}
            Err(_) => busy.push(account.name.clone()),
        }
    }
    if hibernated > 0 {
        let _ = ui.store.borrow_mut().set_hibernated_group(group, true);
    }
    let mut message = format!("Hibernated {hibernated} account(s) in group “{group}”.");
    if !busy.is_empty() {
        message.push_str(&format!(" Skipped busy: {}.", busy.join(", ")));
    }
    ui.status.set_text(&message);
}

/// Wake every hibernated account in a group, recreating its
/// views from its saved tabs.
fn wake_group(ui: &WorkspaceUi, group: &str) {
    let accounts: Vec<model::Account> = ui
        .store
        .borrow()
        .config()
        .accounts
        .iter()
        .filter(|account| account.group.as_deref() == Some(group))
        .cloned()
        .collect();
    if accounts.is_empty() {
        ui.status.set_text("No accounts in this group to wake.");
        return;
    }
    let mut woken = 0;
    for account in &accounts {
        if !ui.browsers.borrow().is_hibernated(&account.id) {
            continue;
        }
        let roots = ui.store.borrow().profile_roots().clone();
        match ui
            .browsers
            .borrow_mut()
            .wake_account(account, &roots, &ui.status)
        {
            Ok(()) => woken += 1,
            Err(error) => {
                ui.status
                    .set_text(&format!("Could not wake {}: {error}", account.name));
                return;
            }
        }
    }
    let _ = ui.store.borrow_mut().set_hibernated_group(group, false);
    ui.status
        .set_text(&format!("Woke {woken} account(s) in group “{group}”."));
}

/// The group the Hibernate/Wake buttons act on: the selected
/// group filter, or the first group when no filter is set.
fn selected_group_for_hibernation(ui: &WorkspaceUi) -> Option<String> {
    ui.store
        .borrow()
        .config()
        .group_filter
        .clone()
        .or_else(|| ui.store.borrow().groups().into_iter().next())
}

fn apply_split(ui: &WorkspaceUi, enabled: bool, paned: &gtk::Paned) {
    let (left_id, right_id, ratio) = {
        let config = ui.store.borrow().config().clone();
        let ids: Vec<String> = config
            .accounts
            .iter()
            .map(|account| account.id.clone())
            .collect();
        let left_id = config.active_account_id.clone();
        let right_id = left_id.as_deref().and_then(|left| {
            presets::pick_split_right(&ids, left, config.split.right_account_id.as_deref())
        });
        (left_id, right_id, config.split.ratio)
    };
    let Some(left_id) = left_id else {
        ui.status.set_text("Split view needs an active account.");
        return;
    };
    let Some(right_id) = right_id else {
        ui.status.set_text("Split view needs a second account.");
        return;
    };
    let mut split = SplitState {
        enabled,
        left_account_id: Some(left_id.clone()),
        right_account_id: Some(right_id.clone()),
        ratio,
    };
    split.normalize();
    if let Err(error) = ui.store.borrow_mut().set_split(split) {
        ui.status
            .set_text(&format!("Could not save split view: {error}"));
        return;
    }
    if !enabled {
        return;
    }
    let (right_account, roots) = {
        let store = ui.store.borrow();
        (
            store.account(&right_id).cloned(),
            store.profile_roots().clone(),
        )
    };
    let Some(right_account) = right_account else {
        return;
    };
    if let Err(error) =
        ui.browsers
            .borrow_mut()
            .activate_secondary(&right_account, &roots, &ui.status)
    {
        ui.status
            .set_text(&format!("Could not open split view: {error}"));
        return;
    }
    position_split(paned, ratio);
    ui.status.set_text(&format!(
        "Split view: {} | {}",
        ui.store
            .borrow()
            .account(&left_id)
            .map(|account| account.name.clone())
            .unwrap_or_default(),
        right_account.name
    ));
}

/// Persist the live tabs of every account, so tabs survive a
/// restart. Failures are reported on the status label, never
/// panicked on: a tab list that cannot be saved must not crash
/// the browser.
fn persist_tabs(
    store: &Rc<RefCell<ConfigStore>>,
    browsers: &Rc<RefCell<BrowserRegistry>>,
    status: &gtk::Label,
) {
    let (tabs, active) = browsers.borrow().snapshot_tabs();
    if let Err(error) = store.borrow_mut().set_saved_tabs(tabs, active) {
        status.set_text(&format!("Tabs changed, but could not be saved: {error}"));
    }
}

fn rebuild_tab_list(
    tab_list: &gtk::Box,
    browsers: &Rc<RefCell<BrowserRegistry>>,
    store: &Rc<RefCell<ConfigStore>>,
    status: &gtk::Label,
    window: &gtk::ApplicationWindow,
) {
    clear_container(tab_list);
    let Some(active_id) = browsers.borrow().active_account_id().map(str::to_owned) else {
        return;
    };
    let tabs = browsers.borrow().tabs_for_account(&active_id);
    let active_tab_id = browsers.borrow().active_tab_id(&active_id);
    for tab in tabs {
        let title = tab.short_display_title();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let button = gtk::Button::new();
        button.set_hexpand(true);
        let tab_label = gtk::Label::new(Some(&title));
        tab_label.set_xalign(0.0);
        tab_label.set_hexpand(true);
        tab_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        tab_label.set_max_width_chars(24);
        button.set_child(Some(&tab_label));
        button.set_tooltip_text(Some(&format!("{}\n{}", tab.display_title(), tab.url)));
        button.add_css_class("tab-button");
        if Some(tab.id.as_str()) == active_tab_id.as_deref() {
            button.add_css_class("tab-active");
        }
        let tab_id = tab.id.clone();
        let account_id = active_id.clone();
        let browsers_for_switch = Rc::clone(browsers);
        let tab_list_for_switch = tab_list.clone();
        let store_for_switch = Rc::clone(store);
        let status_for_switch = status.clone();
        let window_for_switch = window.clone();
        button.connect_clicked(move |_| {
            if browsers_for_switch
                .borrow_mut()
                .switch_tab(&account_id, &tab_id)
            {
                rebuild_tab_list(
                    &tab_list_for_switch,
                    &browsers_for_switch,
                    &store_for_switch,
                    &status_for_switch,
                    &window_for_switch,
                );
            }
        });
        let close_button = gtk::Button::with_label("×");
        close_button.set_tooltip_text(Some("Close tab"));
        close_button.add_css_class("tab-close-button");
        let tab_id_for_close = tab.id.clone();
        let browsers_for_close = Rc::clone(browsers);
        let tab_list_for_close = tab_list.clone();
        let store_for_close = Rc::clone(store);
        let status_for_close = status.clone();
        let window_for_close = window.clone();
        close_button.connect_clicked(move |_| {
            browsers_for_close.borrow_mut().close_tab(&tab_id_for_close);
            rebuild_tab_list(
                &tab_list_for_close,
                &browsers_for_close,
                &store_for_close,
                &status_for_close,
                &window_for_close,
            );
        });
        row.append(&button);
        row.append(&close_button);
        tab_list.append(&row);
    }
    persist_tabs(store, browsers, status);
    let new_tab_button = gtk::Button::with_label("+ New tab");
    new_tab_button.set_tooltip_text(Some("New tab (Ctrl+T)"));
    new_tab_button.add_css_class("tab-new-button");
    let browsers_for_new = Rc::clone(browsers);
    let store_for_new = Rc::clone(store);
    let status_for_new = status.clone();
    let tab_list_for_new = tab_list.clone();
    let window_for_new = window.clone();
    new_tab_button.connect_clicked(move |_| {
        new_tab_for_active_account(
            &browsers_for_new,
            &store_for_new,
            &status_for_new,
            &tab_list_for_new,
            &window_for_new,
        );
    });
    tab_list.append(&new_tab_button);
}

fn new_tab_for_active_account(
    browsers: &Rc<RefCell<BrowserRegistry>>,
    store: &Rc<RefCell<ConfigStore>>,
    status: &gtk::Label,
    tab_list: &gtk::Box,
    window: &gtk::ApplicationWindow,
) {
    let (account, roots) = {
        let store = store.borrow();
        let Some(id) = browsers.borrow().active_account_id().map(str::to_owned) else {
            status.set_text("Choose an account first.");
            return;
        };
        (store.account(&id).cloned(), store.profile_roots().clone())
    };
    let Some(account) = account else {
        status.set_text("Account no longer exists.");
        return;
    };
    match browsers
        .borrow_mut()
        .open_new_tab(&account, &roots, status, &account.url)
    {
        Ok(_) => {
            rebuild_tab_list(tab_list, browsers, store, status, window);
        }
        Err(error) => status.set_text(&format!("Could not open tab: {error}")),
    }
}

fn close_active_tab(
    browsers: &Rc<RefCell<BrowserRegistry>>,
    tab_list: &gtk::Box,
    store: &Rc<RefCell<ConfigStore>>,
    status: &gtk::Label,
    window: &gtk::ApplicationWindow,
) {
    let Some((account_id, tab_id)) = ({
        let browsers = browsers.borrow();
        let account_id = browsers.active_account_id().map(str::to_owned);
        let tab_id = account_id
            .as_deref()
            .and_then(|id| browsers.active_tab_id(id));
        account_id.zip(tab_id)
    }) else {
        return;
    };
    browsers.borrow_mut().close_tab(&tab_id);
    let _ = account_id;
    rebuild_tab_list(tab_list, browsers, store, status, window);
}

fn prompt_new_account<F>(window: &gtk::ApplicationWindow, initial_name: &str, on_accept: F)
where
    F: Fn(String, String, Option<String>, bool) + 'static,
{
    let dialog = gtk::Dialog::builder()
        .title("Add account")
        .modal(true)
        .transient_for(window)
        .default_width(420)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let name_label = gtk::Label::new(Some("Account name"));
    name_label.set_xalign(0.0);
    name_label.add_css_class("section-label");
    let name_entry = gtk::Entry::new();
    name_entry.set_text(initial_name);
    name_entry.set_max_length(80);

    // Preset first: MuseDesk is a Muse workspace by default, so
    // Muse is preselected and marked as the default. Other AIs
    // are picked here; the main window has no address bar.
    let preset_label = gtk::Label::new(Some("AI preset — Muse is the default"));
    preset_label.set_xalign(0.0);
    preset_label.add_css_class("section-label");
    let preset_combo = gtk::ComboBoxText::new();
    for preset in presets() {
        preset_combo.append_text(preset.name);
    }
    preset_combo.append_text(CUSTOM_PRESET_LABEL);
    preset_combo.set_active(Some(0));
    let preset_hint = gtk::Label::new(Some(default_preset().description));
    preset_hint.set_xalign(0.0);
    preset_hint.set_wrap(true);
    preset_hint.add_css_class("subtitle");

    // The custom URL field only appears when "Custom URL" is
    // picked; for a preset it stays hidden.
    let url_label = gtk::Label::new(Some("Custom URL"));
    url_label.set_xalign(0.0);
    url_label.add_css_class("section-label");
    let url_entry = gtk::Entry::new();
    url_entry.set_placeholder_text(Some("https://example.com/chat"));
    url_label.set_visible(false);
    url_entry.set_visible(false);

    let group_label = gtk::Label::new(Some("Group (optional)"));
    group_label.set_xalign(0.0);
    group_label.add_css_class("section-label");
    let group_entry = gtk::Entry::new();
    group_entry.set_placeholder_text(Some("for example: Work"));

    let pin_check = gtk::CheckButton::with_label("Pin this account to the top");
    let error_label = gtk::Label::new(None);
    error_label.set_xalign(0.0);
    error_label.add_css_class("form-error");

    content.append(&name_label);
    content.append(&name_entry);
    content.append(&preset_label);
    content.append(&preset_combo);
    content.append(&preset_hint);
    content.append(&url_label);
    content.append(&url_entry);
    content.append(&group_label);
    content.append(&group_entry);
    content.append(&pin_check);
    content.append(&error_label);

    let url_label_for_preset = url_label.clone();
    let url_entry_for_preset = url_entry.clone();
    let preset_hint_for_preset = preset_hint.clone();
    preset_combo.connect_changed(move |combo| {
        let Some(name) = combo.active_text() else {
            return;
        };
        let is_custom = name.as_str() == CUSTOM_PRESET_LABEL;
        url_label_for_preset.set_visible(is_custom);
        url_entry_for_preset.set_visible(is_custom);
        if is_custom {
            preset_hint_for_preset.set_text("Enter an HTTP or HTTPS address.");
            url_entry_for_preset.grab_focus();
        } else if let Some(preset) = presets()
            .into_iter()
            .find(|preset| preset.name.eq_ignore_ascii_case(name.as_ref()))
        {
            preset_hint_for_preset.set_text(preset.description);
        }
    });

    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Add account", gtk::ResponseType::Other(1));
    dialog.set_default_response(gtk::ResponseType::Other(1));
    let name_for_response = name_entry.clone();
    let preset_for_response = preset_combo.clone();
    let url_for_response = url_entry.clone();
    let group_for_response = group_entry.clone();
    let pin_for_response = pin_check.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Other(1) {
            let name = name_for_response.text().trim().to_owned();
            if name.is_empty() {
                error_label.set_text("Account name cannot be empty.");
                return;
            }
            let selection = preset_for_response
                .active_text()
                .map(|text| text.to_string())
                .unwrap_or_else(|| default_preset().name.to_owned());
            let custom_url = url_for_response.text().trim().to_owned();
            let url = match resolve_account_url(&selection, &custom_url) {
                Ok(url) => url,
                Err(_) => {
                    error_label.set_text("Enter an HTTP or HTTPS address.");
                    return;
                }
            };
            let group = group_for_response.text().trim().to_owned();
            dialog.close();
            on_accept(
                name,
                url,
                if group.is_empty() { None } else { Some(group) },
                pin_for_response.is_active(),
            );
        } else {
            dialog.close();
        }
    });
    dialog.present();
    name_entry.grab_focus();
}

fn show_proxy_dialog(
    window: &gtk::ApplicationWindow,
    store: &Rc<RefCell<ConfigStore>>,
    browsers: &Rc<RefCell<BrowserRegistry>>,
    status: &gtk::Label,
    account_id: &str,
    account_name: &str,
    current_proxy: &str,
) {
    let dialog = gtk::Dialog::builder()
        .title(format!("Proxy — {account_name}"))
        .modal(true)
        .transient_for(window)
        .default_width(420)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let label = gtk::Label::new(Some("Proxy (leave empty for no proxy)"));
    label.set_xalign(0.0);
    label.add_css_class("section-label");
    let entry = gtk::Entry::new();
    entry.set_text(current_proxy);
    entry.set_placeholder_text(Some("http://127.0.0.1:8080 or socks5://127.0.0.1:1080"));
    let note = gtk::Label::new(Some(
        "Proxy credentials are never stored. The proxy is applied to this account's WebKit session; reload the page after saving for it to take effect.",
    ));
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("subtitle");
    let result_label = gtk::Label::new(None);
    result_label.set_xalign(0.0);
    result_label.set_wrap(true);
    result_label.add_css_class("form-error");
    content.append(&label);
    content.append(&entry);
    content.append(&note);
    content.append(&result_label);

    dialog.add_button("Test", gtk::ResponseType::Other(2));
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Save", gtk::ResponseType::Other(1));
    dialog.set_default_response(gtk::ResponseType::Other(1));
    let entry_for_response = entry.clone();
    let result_for_response = result_label.clone();
    let store_for_response = Rc::clone(store);
    let browsers_for_response = Rc::clone(browsers);
    let status_for_response = status.clone();
    let account_id = account_id.to_owned();
    // The test runs on a worker thread; the dialog stays
    // responsive and a spinner label shows while it runs.
    let testing = Rc::new(std::cell::Cell::new(false));
    let testing_for_response = Rc::clone(&testing);
    dialog.connect_response(move |dialog, response| {
        let value = entry_for_response.text().trim().to_owned();
        match response {
            gtk::ResponseType::Other(2) => {
                if testing_for_response.get() {
                    return;
                }
                if value.is_empty() {
                    result_for_response.set_text("No proxy set: nothing to test.");
                    return;
                }
                let config = match proxy::ProxyConfig::parse(&value) {
                    Ok(config) => config,
                    Err(error) => {
                        result_for_response.set_text(&error);
                        return;
                    }
                };
                testing_for_response.set(true);
                result_for_response.set_text(&format!(
                    "Testing {}… (running in the background, the dialog stays responsive)",
                    config.display()
                ));
                let receiver = proxy::test_proxy_async(config);
                let receiver = Rc::new(RefCell::new(receiver));
                let result_for_test = result_for_response.clone();
                let testing_for_test = Rc::clone(&testing_for_response);
                gtk::glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                    use std::sync::mpsc::TryRecvError;
                    match receiver.borrow().try_recv() {
                        Ok(Ok(())) => {
                            result_for_test.set_text("Proxy answered.");
                            testing_for_test.set(false);
                            gtk::glib::ControlFlow::Break
                        }
                        Ok(Err(error)) => {
                            result_for_test.set_text(&error);
                            testing_for_test.set(false);
                            gtk::glib::ControlFlow::Break
                        }
                        Err(TryRecvError::Empty) => gtk::glib::ControlFlow::Continue,
                        Err(TryRecvError::Disconnected) => {
                            result_for_test.set_text("Proxy test ended without an answer.");
                            testing_for_test.set(false);
                            gtk::glib::ControlFlow::Break
                        }
                    }
                });
            }
            gtk::ResponseType::Other(1) => {
                match store_for_response
                    .borrow_mut()
                    .set_proxy_url(&account_id, value.clone())
                {
                    Ok(_) => {
                        browsers_for_response
                            .borrow()
                            .apply_proxy_for_account(&account_id, &value);
                        status_for_response.set_text("Proxy setting saved and applied.");
                        dialog.close();
                    }
                    Err(error) => {
                        result_for_response.set_text(&format!("Could not save proxy: {error}"))
                    }
                }
            }
            _ => dialog.close(),
        }
    });
    dialog.present();
}

/// Open a local file or folder with the desktop's default app,
/// through gio's default URI handler. Errors are reported on the
/// status label instead of failing silently. The window argument
/// is kept so callers read naturally; the handler itself needs
/// no parent window.
fn open_with_default_app(_window: &gtk::ApplicationWindow, uri: &str, status: &gtk::Label) {
    if let Err(error) =
        gtk::gio::AppInfo::launch_default_for_uri(uri, None::<&gtk::gio::AppLaunchContext>)
    {
        status.set_text(&format!("Could not open {uri}: {error}"));
    }
}

/// Downloads dialog: the persisted download history, newest
/// first, with Open and Show in folder for every finished
/// download. Failed downloads show their reason and have no
/// Open button. History is cleared only when the user asks.
fn show_downloads_dialog(ui: &WorkspaceUi) {
    let dialog = gtk::Dialog::builder()
        .title("Downloads")
        .modal(true)
        .transient_for(&ui.window)
        .default_width(520)
        .default_height(420)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let registry_records = ui.browsers.borrow().download_history_records();
    let records = if registry_records.is_empty() {
        ui.store.borrow().config().download_history.clone()
    } else {
        registry_records
    };
    if let Some(latest) = ui.browsers.borrow().latest_finished_download() {
        let latest_label = gtk::Label::new(Some(&format!("Latest finished: {}", latest.file_name)));
        latest_label.set_xalign(0.0);
        latest_label.add_css_class("subtitle");
        content.append(&latest_label);
    }
    if records.is_empty() {
        let empty = gtk::Label::new(Some("No downloads yet."));
        empty.set_xalign(0.0);
        empty.add_css_class("empty-state");
        list.append(&empty);
    }
    for record in &records {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let name = gtk::Label::new(Some(&record.file_name));
        name.set_xalign(0.0);
        name.set_ellipsize(gtk::pango::EllipsizeMode::End);
        name.set_max_width_chars(48);
        let detail = gtk::Label::new(Some(&match &record.status {
            downloads::DownloadStatus::Finished => record.path.display().to_string(),
            downloads::DownloadStatus::Failed(reason) => format!("Failed: {reason}"),
        }));
        detail.set_xalign(0.0);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        detail.set_max_width_chars(64);
        detail.add_css_class("subtitle");
        row.append(&name);
        row.append(&detail);
        if record.is_finished() {
            let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let open_button = gtk::Button::with_label("Open");
            open_button.add_css_class("secondary-button");
            let show_button = gtk::Button::with_label("Show in folder");
            show_button.add_css_class("secondary-button");
            let window = ui.window.clone();
            let status = ui.status.clone();
            let path = record.path.clone();
            open_button.connect_clicked(move |_| {
                open_with_default_app(&window, &downloads::file_uri(&path), &status);
            });
            let window = ui.window.clone();
            let status = ui.status.clone();
            let folder = record
                .path
                .parent()
                .map(|parent| parent.to_path_buf())
                .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
            show_button.connect_clicked(move |_| {
                open_with_default_app(&window, &downloads::file_uri(&folder), &status);
            });
            buttons.append(&open_button);
            buttons.append(&show_button);
            row.append(&buttons);
        }
        list.append(&row);
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_min_content_height(240);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    dialog.add_button("Clear history", gtk::ResponseType::Other(2));
    dialog.add_button("Close", gtk::ResponseType::Cancel);
    let ui_for_response = ui.clone();
    let list_for_response = list.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Other(2) {
            if ui_for_response
                .store
                .borrow_mut()
                .clear_download_history()
                .is_ok()
            {
                ui_for_response
                    .browsers
                    .borrow_mut()
                    .clear_download_history();
                clear_container(&list_for_response);
                let empty = gtk::Label::new(Some("No downloads yet."));
                empty.set_xalign(0.0);
                empty.add_css_class("empty-state");
                list_for_response.append(&empty);
            }
            return;
        }
        dialog.close();
    });
    dialog.present();
}

/// Recent activity dialog: the status history, newest first.
/// Important messages (download finished/failed, broadcast
/// results, errors) are the ones the pill keeps until dismissed.
fn show_activity_dialog(ui: &WorkspaceUi, history: &Rc<RefCell<activity::StatusHistory>>) {
    let dialog = gtk::Dialog::builder()
        .title("Recent activity")
        .modal(true)
        .transient_for(&ui.window)
        .default_width(520)
        .default_height(420)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    if let Some(last_important) = history.borrow().last_important() {
        let important_label = gtk::Label::new(Some(&format!("Last important: {last_important}")));
        important_label.set_xalign(0.0);
        important_label.set_wrap(true);
        important_label.add_css_class("activity-important");
        content.append(&important_label);
    }
    let entries = history.borrow().entries().to_vec();
    if entries.is_empty() {
        let empty = gtk::Label::new(Some("No activity yet."));
        empty.set_xalign(0.0);
        empty.add_css_class("empty-state");
        content.append(&empty);
    }
    let list = gtk::Box::new(gtk::Orientation::Vertical, 6);
    for entry in &entries {
        let label = gtk::Label::new(Some(entry));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        if activity::is_important_status(entry) {
            label.add_css_class("activity-important");
        }
        list.append(&label);
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_min_content_height(240);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    dialog.add_button("Clear", gtk::ResponseType::Other(3));
    dialog.add_button("Close", gtk::ResponseType::Cancel);
    let history_for_response = history.clone();
    let ui_for_response = ui.clone();
    dialog.connect_response(move |dialog, response| {
        if response == gtk::ResponseType::Other(3) {
            history_for_response.borrow_mut().clear();
            let _ = ui_for_response
                .store
                .borrow_mut()
                .set_last_important_status("");
            dialog.close();
            return;
        }
        dialog.close();
    });
    dialog.present();
}

/// Broadcast compare view: one row per target account, side by
/// side, with its status and a note field where the user writes
/// what that account actually answered. The app never reads page
/// content, so the note is the compare record.
fn show_broadcast_compare_dialog(ui: &WorkspaceUi, plan: Rc<RefCell<broadcast::BroadcastPlan>>) {
    let dialog = gtk::Dialog::builder()
        .title("Broadcast results — compare")
        .modal(true)
        .transient_for(&ui.window)
        .default_width(560)
        .default_height(480)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let prompt_label = gtk::Label::new(Some(&format!(
        "Prompt: {}",
        plan.borrow().prompt.chars().take(200).collect::<String>()
    )));
    prompt_label.set_xalign(0.0);
    prompt_label.set_wrap(true);
    prompt_label.add_css_class("subtitle");
    content.append(&prompt_label);

    let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
    for row in plan.borrow().compare_rows() {
        let account_id = plan
            .borrow()
            .targets
            .iter()
            .find(|target| target.account_name == row.account_name)
            .map(|target| target.account_id.clone())
            .unwrap_or_default();
        let section = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let header = gtk::Label::new(Some(&format!("{} — {}", row.account_name, row.status)));
        header.set_xalign(0.0);
        header.set_wrap(true);
        header.add_css_class("section-label");
        let note_entry = gtk::Entry::new();
        note_entry.set_placeholder_text(Some("What did this account answer? (your note)"));
        note_entry.set_text(&row.note);
        let plan_for_note = Rc::clone(&plan);
        let account_for_note = account_id.clone();
        note_entry.connect_changed(move |entry| {
            plan_for_note
                .borrow_mut()
                .set_note(&account_for_note, entry.text().as_ref());
        });
        let open_button = gtk::Button::with_label("Open account");
        open_button.add_css_class("secondary-button");
        let ui_for_open = ui.clone();
        let account_for_open = account_id.clone();
        open_button.connect_clicked(move |_| {
            activate_account(
                &account_for_open,
                &ui_for_open.store,
                &ui_for_open.browsers,
                &ui_for_open.status,
                &ui_for_open.account_list,
            );
            rebuild_tab_list(
                &ui_for_open.tab_list,
                &ui_for_open.browsers,
                &ui_for_open.store,
                &ui_for_open.status,
                &ui_for_open.window,
            );
        });
        section.append(&header);
        section.append(&note_entry);
        section.append(&open_button);
        list.append(&section);
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_min_content_height(240);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    dialog.add_button("Close", gtk::ResponseType::Cancel);
    dialog.connect_response(move |dialog, _| dialog.close());
    dialog.present();
}

fn show_context_cards_dialog(ui: &WorkspaceUi) {
    let dialog = gtk::Dialog::builder()
        .title("Context cards")
        .modal(true)
        .transient_for(&ui.window)
        .default_width(480)
        .default_height(520)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let select_label = gtk::Label::new(Some("Card"));
    select_label.set_xalign(0.0);
    select_label.add_css_class("section-label");
    let combo = gtk::ComboBoxText::new();
    let title_label = gtk::Label::new(Some("Title"));
    title_label.set_xalign(0.0);
    title_label.add_css_class("section-label");
    let title_entry = gtk::Entry::new();
    let body_label = gtk::Label::new(Some("Text"));
    body_label.set_xalign(0.0);
    body_label.add_css_class("section-label");
    let body_view = gtk::TextView::new();
    body_view.set_wrap_mode(gtk::WrapMode::Word);
    body_view.set_vexpand(true);
    let body_scroll = gtk::ScrolledWindow::new();
    body_scroll.set_vexpand(true);
    body_scroll.set_min_content_height(180);
    body_scroll.set_child(Some(&body_view));
    let hint = gtk::Label::new(Some(
        "Inject never sends automatically: after you confirm, the card text is copied to the clipboard and the target account is opened, so you paste and send it yourself.",
    ));
    hint.set_wrap(true);
    hint.set_xalign(0.0);
    hint.add_css_class("subtitle");
    // Target account picker: inject opens the chosen account,
    // not only whichever account happens to be active.
    let target_label = gtk::Label::new(Some("Target account"));
    target_label.set_xalign(0.0);
    target_label.add_css_class("section-label");
    let target_combo = gtk::ComboBoxText::new();
    let active_id = ui.browsers.borrow().active_account_id().map(str::to_owned);
    for account in ui.store.borrow().config().accounts.iter() {
        target_combo.append(Some(&account.id), &account.name);
    }
    if let Some(id) = active_id {
        target_combo.set_active_id(Some(&id));
    } else {
        target_combo.set_active(Some(0));
    }
    let result_label = gtk::Label::new(None);
    result_label.set_xalign(0.0);
    result_label.set_wrap(true);
    result_label.add_css_class("form-error");

    content.append(&select_label);
    content.append(&combo);
    content.append(&title_label);
    content.append(&title_entry);
    content.append(&body_label);
    content.append(&body_scroll);
    content.append(&target_label);
    content.append(&target_combo);
    content.append(&hint);
    content.append(&result_label);

    let refresh = |combo: &gtk::ComboBoxText, store: &Rc<RefCell<ConfigStore>>| {
        combo.remove_all();
        for card in &store.borrow().config().context_cards {
            combo.append(Some(&card.id), &card.title);
        }
        combo.set_active(Some(0));
    };
    refresh(&combo, &ui.store);

    let load_selected = {
        let combo = combo.clone();
        let title_entry = title_entry.clone();
        let body_view = body_view.clone();
        let store = Rc::clone(&ui.store);
        move || {
            let Some(id) = combo.active_id().map(|id| id.to_string()) else {
                return;
            };
            if let Some(card) = store
                .borrow()
                .config()
                .context_cards
                .iter()
                .find(|card| card.id == id)
                .cloned()
            {
                title_entry.set_text(&card.title);
                body_view.buffer().set_text(&card.body);
            }
        }
    };
    load_selected();
    let load_for_change = load_selected.clone();
    combo.connect_changed(move |_| load_for_change());

    dialog.add_button("New", gtk::ResponseType::Other(3));
    dialog.add_button("Delete", gtk::ResponseType::Other(4));
    dialog.add_button("Inject…", gtk::ResponseType::Other(2));
    dialog.add_button("Save", gtk::ResponseType::Other(1));
    dialog.add_button("Close", gtk::ResponseType::Cancel);
    dialog.set_default_response(gtk::ResponseType::Other(1));

    let ui_for_response = ui.clone();
    let combo_for_response = combo.clone();
    let title_for_response = title_entry.clone();
    let body_for_response = body_view.clone();
    let result_for_response = result_label.clone();
    dialog.connect_response(move |dialog, response| {
        let ui = ui_for_response.clone();
        let title = title_for_response.text().trim().to_owned();
        let buffer = body_for_response.buffer();
        let body = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        match response {
            gtk::ResponseType::Other(3) => {
                title_for_response.set_text("");
                body_for_response.buffer().set_text("");
                combo_for_response.set_active(None);
                result_for_response.set_text("New card: fill in title and text, then Save.");
            }
            gtk::ResponseType::Other(4) => {
                let Some(id) = combo_for_response.active_id().map(|id| id.to_string()) else {
                    result_for_response.set_text("Select a card to delete.");
                    return;
                };
                match ui.store.borrow_mut().delete_context_card(&id) {
                    Ok(_) => {
                        refresh(&combo_for_response, &ui.store);
                        title_for_response.set_text("");
                        body_for_response.buffer().set_text("");
                        result_for_response.set_text("Card deleted.");
                    }
                    Err(error) => {
                        result_for_response.set_text(&format!("Could not delete card: {error}"))
                    }
                }
            }
            gtk::ResponseType::Other(2) => {
                if title.is_empty() || body.trim().is_empty() {
                    result_for_response
                        .set_text("Fill in a title and text before injecting.");
                    return;
                }
                let preview = context_cards::ContextCard::new(&title, &body)
                    .map(|card| card.inject_preview())
                    .unwrap_or_default();
                let confirm = gtk::MessageDialog::builder()
                    .modal(true)
                    .transient_for(&ui.window)
                    .message_type(gtk::MessageType::Question)
                    .buttons(gtk::ButtonsType::None)
                    .text("Inject this card?")
                    .secondary_text(format!(
                        "The text below will be copied to the clipboard and the active account opened. Nothing is sent automatically.\n\n{preview}"
                    ))
                    .build();
                confirm.add_button("Cancel", gtk::ResponseType::Cancel);
                confirm.add_button("Copy and open account", gtk::ResponseType::Other(1));
                confirm.set_default_response(gtk::ResponseType::Cancel);
                let ui_for_confirm = ui.clone();
                let body_for_confirm = body.clone();
                let result_for_confirm = result_for_response.clone();
                let target_for_confirm = target_combo
                    .active_id()
                    .map(|id| id.to_string());
                confirm.connect_response(move |confirm, response| {
                    confirm.close();
                    if response == gtk::ResponseType::Other(1) {
                        if let Some(display) = gtk::gdk::Display::default() {
                            display.clipboard().set_text(&body_for_confirm);
                        }
                        if let Some(target_id) = target_for_confirm.clone() {
                            activate_account(
                                &target_id,
                                &ui_for_confirm.store,
                                &ui_for_confirm.browsers,
                                &ui_for_confirm.status,
                                &ui_for_confirm.account_list,
                            );
                            rebuild_tab_list(
                                &ui_for_confirm.tab_list,
                                &ui_for_confirm.browsers,
                                &ui_for_confirm.store,
                                &ui_for_confirm.status,
                                &ui_for_confirm.window,
                            );
                        }
                        ui_for_confirm
                            .status
                            .set_text("Card copied to clipboard. Paste it in the open chat.");
                        result_for_confirm
                            .set_text("Copied to clipboard. Paste it in the open chat.");
                    }
                });
                confirm.present();
            }
            gtk::ResponseType::Other(1) => {
                let selected_id = combo_for_response.active_id().map(|id| id.to_string());
                let result = match selected_id {
                    Some(id) => ui
                        .store
                        .borrow_mut()
                        .update_context_card(&id, &title, &body),
                    None => ui.store.borrow_mut().add_context_card(&title, &body),
                };
                match result {
                    Ok(card) => {
                        refresh(&combo_for_response, &ui.store);
                        combo_for_response.set_active_id(Some(&card.id));
                        result_for_response.set_text("Card saved.");
                    }
                    Err(error) => {
                        result_for_response.set_text(&format!("Could not save card: {error}"))
                    }
                }
            }
            _ => dialog.close(),
        }
    });
    dialog.present();
}

fn show_broadcast_dialog(ui: &WorkspaceUi) {
    let dialog = gtk::Dialog::builder()
        .title("Broadcast prompt")
        .modal(true)
        .transient_for(&ui.window)
        .default_width(480)
        .default_height(520)
        .build();
    let content = dialog.content_area();
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.set_spacing(8);

    let prompt_label = gtk::Label::new(Some("Prompt"));
    prompt_label.set_xalign(0.0);
    prompt_label.add_css_class("section-label");
    let prompt_view = gtk::TextView::new();
    prompt_view.set_wrap_mode(gtk::WrapMode::Word);
    prompt_view.set_vexpand(true);
    let prompt_scroll = gtk::ScrolledWindow::new();
    prompt_scroll.set_vexpand(true);
    prompt_scroll.set_min_content_height(140);
    prompt_scroll.set_child(Some(&prompt_view));

    let targets_label = gtk::Label::new(Some(
        "Send to (manual send: prompt is copied, you paste and send)",
    ));
    targets_label.set_xalign(0.0);
    targets_label.set_wrap(true);
    targets_label.add_css_class("section-label");
    let targets_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let mut checks: Vec<(String, gtk::CheckButton)> = Vec::new();
    for account in ui.store.borrow().visible_accounts() {
        let check = gtk::CheckButton::with_label(&account.name);
        check.set_active(true);
        targets_box.append(&check);
        checks.push((account.id, check));
    }
    let result_label = gtk::Label::new(None);
    result_label.set_xalign(0.0);
    result_label.set_wrap(true);
    result_label.add_css_class("form-error");

    content.append(&prompt_label);
    content.append(&prompt_scroll);
    content.append(&targets_label);
    content.append(&targets_box);
    content.append(&result_label);

    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Broadcast…", gtk::ResponseType::Other(1));
    dialog.set_default_response(gtk::ResponseType::Other(1));

    let ui_for_response = ui.clone();
    let prompt_for_response = prompt_view.clone();
    let result_for_response = result_label.clone();
    let checks_for_response = checks.clone();
    dialog.connect_response(move |dialog, response| {
        if response != gtk::ResponseType::Other(1) {
            dialog.close();
            return;
        }
        let buffer = prompt_for_response.buffer();
        let prompt = buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string();
        let targets: Vec<(String, String)> = checks_for_response
            .iter()
            .filter(|(_, check)| check.is_active())
            .filter_map(|(id, _)| {
                ui_for_response
                    .store
                    .borrow()
                    .account(id)
                    .map(|account| (account.id.clone(), account.name.clone()))
            })
            .collect();
        let plan = match plan_broadcast(&prompt, targets) {
            Ok(plan) => std::rc::Rc::new(std::cell::RefCell::new(plan)),
            Err(error) => {
                result_for_response.set_text(&format!("{error}"));
                return;
            }
        };
        let count = plan.borrow().targets.len();
        let batch_count = plan.borrow().batches().len();
        let confirm = gtk::MessageDialog::builder()
            .modal(true)
            .transient_for(&ui_for_response.window)
            .message_type(gtk::MessageType::Question)
            .buttons(gtk::ButtonsType::None)
            .text(format!("Broadcast to {count} account(s)?"))
            .secondary_text(format!(
                "Each account will be opened in turn (in {batch_count} batch(es) of at most 2) and the prompt copied to the clipboard. Nothing is sent automatically — paste and send in each chat yourself.",
            ))
            .build();
        confirm.add_button("Cancel", gtk::ResponseType::Cancel);
        confirm.add_button("Broadcast", gtk::ResponseType::Other(1));
        confirm.set_default_response(gtk::ResponseType::Cancel);
        let ui_for_confirm = ui_for_response.clone();
        let result_for_confirm = result_for_response.clone();
        let prompt_for_confirm = plan.borrow().prompt.clone();
        confirm.connect_response(move |confirm, response| {
            confirm.close();
            if response != gtk::ResponseType::Other(1) {
                return;
            }
            for target in plan.borrow().targets.clone() {
                let (account, roots) = {
                    let store = ui_for_confirm.store.borrow();
                    (
                        store.account(&target.account_id).cloned(),
                        store.profile_roots().clone(),
                    )
                };
                let Some(account) = account else {
                    plan.borrow_mut()
                        .mark_failed(&target.account_id, "account no longer exists");
                    continue;
                };
                match ui_for_confirm
                    .browsers
                    .borrow_mut()
                    .activate(&account, &roots, &ui_for_confirm.status)
                {
                    Ok(()) => {
                        if let Some(display) = gtk::gdk::Display::default() {
                            display.clipboard().set_text(&prompt_for_confirm);
                        }
                        plan.borrow_mut().mark_opened(&target.account_id);
                    }
                    Err(error) => plan
                        .borrow_mut()
                        .mark_failed(&target.account_id, &error.to_string()),
                }
            }
            let summary = plan.borrow().summary();
            result_for_confirm.set_text(&summary);
            ui_for_confirm.status.set_text(&summary);
            rebuild_tab_list(
                &ui_for_confirm.tab_list,
                &ui_for_confirm.browsers,
                &ui_for_confirm.store,
                &ui_for_confirm.status,
                &ui_for_confirm.window,
            );
            // Side-by-side compare: one row per target with its
            // status and a note field for what it answered.
            show_broadcast_compare_dialog(&ui_for_confirm, Rc::clone(&plan));
        });
        confirm.present();
    });
    dialog.present();
}

fn import_workspace_from(backup_path: PathBuf, ui: &WorkspaceUi) {
    ui.status.set_text("Importing account backup…");
    ui.browsers.borrow_mut().clear_all();
    clear_container(&ui.account_list);

    let result = ui.store.borrow_mut().import_workspace(&backup_path);
    match result {
        Ok(summary) => {
            let account_count = summary.account_count;
            let config_backup = summary.config_backup;
            let (accounts, theme, active_id) = {
                let store = ui.store.borrow();
                (
                    store.config().accounts.clone(),
                    store.config().theme,
                    store.config().active_account_id.clone(),
                )
            };
            populate_account_rows(
                accounts,
                &RowUi {
                    list: ui.account_list.clone(),
                    store: Rc::clone(&ui.store),
                    browsers: Rc::clone(&ui.browsers),
                    status: ui.status.clone(),
                    window: ui.window.clone(),
                    tab_list: ui.tab_list.clone(),
                },
            );
            ui.theme_controller.set_preference(theme);
            sync_theme_buttons(&ui.theme_segments, theme);
            if let Some(active_id) = active_id {
                activate_account(
                    &active_id,
                    &ui.store,
                    &ui.browsers,
                    &ui.status,
                    &ui.account_list,
                );
                ui.status
                    .set_text(&format!("Imported {account_count} account(s) from backup."));
                if let Some(backup_path) = config_backup {
                    ui.status.set_tooltip_text(Some(&format!(
                        "Previous configuration saved to {}",
                        backup_path.display()
                    )));
                }
            } else {
                ui.browsers.borrow_mut().show_empty();
                sync_active_account_button(&ui.account_list, "");
                ui.status.set_text(&format!(
                    "Imported backup with {account_count} account(s). Add an account to continue."
                ));
            }
            rebuild_tab_list(
                &ui.tab_list,
                &ui.browsers,
                &ui.store,
                &ui.status,
                &ui.window,
            );
        }
        Err(error) => {
            let (accounts, active_id) = {
                let store = ui.store.borrow();
                (
                    store.config().accounts.clone(),
                    store.config().active_account_id.clone(),
                )
            };
            populate_account_rows(
                accounts,
                &RowUi {
                    list: ui.account_list.clone(),
                    store: Rc::clone(&ui.store),
                    browsers: Rc::clone(&ui.browsers),
                    status: ui.status.clone(),
                    window: ui.window.clone(),
                    tab_list: ui.tab_list.clone(),
                },
            );
            if let Some(active_id) = active_id {
                activate_account(
                    &active_id,
                    &ui.store,
                    &ui.browsers,
                    &ui.status,
                    &ui.account_list,
                );
            } else {
                ui.browsers.borrow_mut().show_empty();
                sync_active_account_button(&ui.account_list, "");
            }
            rebuild_tab_list(
                &ui.tab_list,
                &ui.browsers,
                &ui.store,
                &ui.status,
                &ui.window,
            );
            ui.status
                .set_text(&format!("Could not import backup: {error}"));
        }
    }
}

fn find_account_row(list: &gtk::Box, id: &str) -> Option<gtk::Widget> {
    let mut child = list.first_child();
    while let Some(widget) = child {
        if widget
            .downcast_ref::<gtk::Box>()
            .is_some_and(|row| row.widget_name().as_str() == id)
        {
            return Some(widget);
        }
        child = widget.next_sibling();
    }
    None
}

fn delete_account(
    id: &str,
    store: &Rc<RefCell<ConfigStore>>,
    browsers: &Rc<RefCell<BrowserRegistry>>,
    account_list: &gtk::Box,
    status: &gtk::Label,
) {
    let was_active = browsers.borrow().active_account_id() == Some(id);
    let deleted = match store.borrow_mut().delete_account(id) {
        Ok(Some(account)) => account,
        Ok(None) => {
            status.set_text("Account no longer exists.");
            return;
        }
        Err(error) => {
            status.set_text(&format!("Could not delete account: {error}"));
            return;
        }
    };

    browsers.borrow_mut().remove_account(id);
    if let Some(row) = find_account_row(account_list, id) {
        account_list.remove(&row);
    }
    let cleanup_error = store.borrow().remove_account_profile(&deleted.id).err();
    let next_active_id = store.borrow().config().active_account_id.clone();

    if was_active {
        if let Some(next_id) = next_active_id {
            activate_account(&next_id, store, browsers, status, account_list);
            if let Some(error) = cleanup_error {
                status.set_text(&format!(
                    "{} Profile data could not be fully removed: {error}",
                    status.text()
                ));
            }
        } else {
            browsers.borrow_mut().show_empty();
            sync_active_account_button(account_list, "");
            status.set_text(&format!(
                "Deleted {}. Add an account to continue.",
                deleted.name
            ));
            if let Some(error) = cleanup_error {
                status.set_text(&format!(
                    "{} Profile data could not be fully removed: {error}",
                    status.text()
                ));
            }
        }
    } else {
        status.set_text(&format!("Deleted {}.", deleted.name));
        if let Some(error) = cleanup_error {
            status.set_text(&format!(
                "{} Profile data could not be fully removed: {error}",
                status.text()
            ));
        }
    }
}

fn activate_account(
    id: &str,
    store: &Rc<RefCell<ConfigStore>>,
    browsers: &Rc<RefCell<BrowserRegistry>>,
    status: &gtk::Label,
    account_list: &gtk::Box,
) {
    let (account, profile_roots) = {
        let store = store.borrow();
        (store.account(id).cloned(), store.profile_roots().clone())
    };
    let Some(account) = account else {
        status.set_text("Account no longer exists.");
        return;
    };

    if let Err(error) = browsers
        .borrow_mut()
        .activate(&account, &profile_roots, status)
    {
        status.set_text(&format!("Could not open account profile: {error}"));
        return;
    }

    sync_active_account_button(account_list, id);
    status.set_text(&format!("{} · isolated profile", account.name));
    if let Err(error) = store.borrow_mut().set_active_account(id) {
        status.set_text(&format!(
            "Account opened, but config could not be saved: {error}"
        ));
    }
}

fn sync_active_account_button(account_list: &gtk::Box, active_id: &str) {
    let mut child = account_list.first_child();
    while let Some(widget) = child {
        if let Some(row) = widget.downcast_ref::<gtk::Box>() {
            let is_active = row.widget_name().as_str() == active_id;
            if let Some(button) = row
                .first_child()
                .and_then(|child| child.downcast::<gtk::Button>().ok())
            {
                if is_active {
                    button.add_css_class("active-account");
                } else {
                    button.remove_css_class("active-account");
                }
            }
        }
        child = widget.next_sibling();
    }
}
