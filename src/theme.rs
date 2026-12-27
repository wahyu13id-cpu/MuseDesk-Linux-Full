use crate::model::ThemePreference;
use gtk::gio;
use gtk::prelude::WidgetExt;
use gtk4 as gtk;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const PORTAL_BUS_NAME: &str = "org.freedesktop.portal.Desktop";
const PORTAL_OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SETTINGS_INTERFACE: &str = "org.freedesktop.portal.Settings";
const PORTAL_APPEARANCE_NAMESPACE: &str = "org.freedesktop.appearance";
const PORTAL_COLOR_SCHEME_KEY: &str = "color-scheme";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveTheme {
    Light,
    Dark,
}

pub fn resolve_theme(preference: ThemePreference, system_is_dark: bool) -> EffectiveTheme {
    match preference {
        ThemePreference::Light => EffectiveTheme::Light,
        ThemePreference::Dark => EffectiveTheme::Dark,
        ThemePreference::System => {
            if system_is_dark {
                EffectiveTheme::Dark
            } else {
                EffectiveTheme::Light
            }
        }
    }
}

/// Owns the display-wide application stylesheet and keeps it in sync with the
/// stored preference and the desktop's system appearance.
pub struct ThemeController {
    display: gtk::gdk::Display,
    provider: gtk::CssProvider,
    preference: Cell<ThemePreference>,
    system_dark: Cell<bool>,
    effective: Cell<EffectiveTheme>,
    portal_available: Cell<bool>,
    _portal_subscription: RefCell<Option<gio::SignalSubscription>>,
}

impl ThemeController {
    pub fn install(display: &gtk::gdk::Display, preference: ThemePreference) -> Rc<Self> {
        let provider = gtk::CssProvider::new();
        gtk::style_context_add_provider_for_display(
            display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let session_bus = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>).ok();
        let portal_dark = session_bus
            .as_ref()
            .and_then(portal_theme::read_color_scheme);
        let gtk_dark = gtk::Settings::default()
            .is_some_and(|settings| settings.is_gtk_application_prefer_dark_theme());
        let system_dark = portal_dark.unwrap_or(gtk_dark);
        let effective = resolve_theme(preference, system_dark);
        provider.load_from_data(&css_for(effective));

        let controller = Rc::new(Self {
            display: display.clone(),
            provider,
            preference: Cell::new(preference),
            system_dark: Cell::new(system_dark),
            effective: Cell::new(effective),
            portal_available: Cell::new(portal_dark.is_some()),
            _portal_subscription: RefCell::new(None),
        });

        // Fallback for desktops without the XDG Settings portal: GTK exposes
        // the desktop's prefer-dark hint through its own settings.
        if let Some(settings) = gtk::Settings::default() {
            let weak = Rc::downgrade(&controller);
            settings.connect_gtk_application_prefer_dark_theme_notify(move |settings| {
                let Some(controller) = weak.upgrade() else {
                    return;
                };
                if !controller.portal_available.get() {
                    controller.set_system_dark(settings.is_gtk_application_prefer_dark_theme());
                }
            });
        }

        if let Some(connection) = session_bus {
            let weak = Rc::downgrade(&controller);
            let subscription = connection.subscribe_to_signal(
                Some(PORTAL_BUS_NAME),
                Some(PORTAL_SETTINGS_INTERFACE),
                Some("SettingChanged"),
                Some(PORTAL_OBJECT_PATH),
                Some(PORTAL_APPEARANCE_NAMESPACE),
                gio::DBusSignalFlags::empty(),
                move |signal| {
                    let Some(controller) = weak.upgrade() else {
                        return;
                    };
                    if let Some(dark) = portal_theme::parse_setting_changed(signal.parameters) {
                        controller.portal_available.set(true);
                        controller.set_system_dark(dark);
                    }
                },
            );
            *controller._portal_subscription.borrow_mut() = Some(subscription);
        }

        controller
    }

    pub fn preference(&self) -> ThemePreference {
        self.preference.get()
    }

    pub fn set_preference(&self, preference: ThemePreference) {
        self.preference.set(preference);
        self.refresh();
    }

    fn set_system_dark(&self, dark: bool) {
        if self.system_dark.replace(dark) != dark {
            self.refresh();
        }
    }

    fn refresh(&self) {
        let effective = resolve_theme(self.preference.get(), self.system_dark.get());
        let previous = self.effective.replace(effective);
        if std::env::var_os("MUSEDESK_DEBUG_THEME").is_some() {
            eprintln!(
                "DEBUG refresh pref={:?} system_dark={} effective={:?} previous={:?}",
                self.preference.get(),
                self.system_dark.get(),
                effective,
                previous
            );
        }
        if previous != effective {
            self.provider.load_from_data(&css_for(effective));
            gtk::style_context_remove_provider_for_display(&self.display, &self.provider);
            gtk::style_context_add_provider_for_display(
                &self.display,
                &self.provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            // GTK does not consistently schedule a repaint for a programmatic
            // CSS provider reload on X11/XWayland; redraw every open window so
            // live system-theme changes are visible immediately.
            gtk::glib::idle_add_local_once(|| {
                for window in gtk::Window::list_toplevels() {
                    window.queue_draw();
                }
            });
            if std::env::var_os("MUSEDESK_DEBUG_THEME").is_some() {
                eprintln!("DEBUG refresh scheduled idle redraw");
            }
        }
    }
}

mod portal_theme {
    use super::{
        PORTAL_APPEARANCE_NAMESPACE, PORTAL_BUS_NAME, PORTAL_COLOR_SCHEME_KEY, PORTAL_OBJECT_PATH,
        PORTAL_SETTINGS_INTERFACE,
    };
    use gtk4::gio;
    use gtk4::glib;
    use gtk4::glib::prelude::ToVariant;

    pub fn read_color_scheme(connection: &gio::DBusConnection) -> Option<bool> {
        let reply_type = glib::VariantTy::new("(v)").ok()?;
        let parameters = (PORTAL_APPEARANCE_NAMESPACE, PORTAL_COLOR_SCHEME_KEY).to_variant();
        let reply = connection
            .call_sync(
                Some(PORTAL_BUS_NAME),
                PORTAL_OBJECT_PATH,
                PORTAL_SETTINGS_INTERFACE,
                "Read",
                Some(&parameters),
                Some(reply_type),
                gio::DBusCallFlags::NONE,
                500,
                None::<&gio::Cancellable>,
            )
            .ok()?;
        parse_color_scheme(&reply.child_value(0))
    }

    pub fn parse_setting_changed(parameters: &glib::Variant) -> Option<bool> {
        let namespace = parameters.child_value(0).get::<String>()?;
        let key = parameters.child_value(1).get::<String>()?;
        if namespace != PORTAL_APPEARANCE_NAMESPACE || key != PORTAL_COLOR_SCHEME_KEY {
            return None;
        }
        parse_color_scheme(&parameters.child_value(2))
    }

    pub(super) fn parse_color_scheme(value: &glib::Variant) -> Option<bool> {
        match unwrap_u32(value.clone())? {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    /// The portal specification wraps the value in a variant, and some
    /// portal implementations return a second variant layer. Unwrap until the
    /// underlying uint32 is reached.
    fn unwrap_u32(mut value: glib::Variant) -> Option<u32> {
        for _ in 0..4 {
            if value.type_() == glib::VariantTy::UINT32 {
                return value.get::<u32>();
            }
            if value.type_() != glib::VariantTy::VARIANT {
                return None;
            }
            value = value.as_variant()?;
        }
        None
    }
}

pub fn css_for(theme: EffectiveTheme) -> String {
    let mut css = String::new();
    for (name, value) in color_tokens(theme) {
        css.push_str("@define-color ");
        css.push_str(name);
        css.push(' ');
        css.push_str(value);
        css.push_str(";\n");
    }
    css.push_str(BASE_CSS);
    css
}

fn color_tokens(theme: EffectiveTheme) -> &'static [(&'static str, &'static str)] {
    match theme {
        EffectiveTheme::Light => &LIGHT_TOKENS,
        EffectiveTheme::Dark => &DARK_TOKENS,
    }
}

const DARK_TOKENS: [(&str, &str); 32] = [
    ("window_bg", "#080a0b"),
    ("window_bg_end", "#0c0f12"),
    ("text", "#f7f6f1"),
    ("muted", "#c6cac5"),
    ("surface", "rgba(16, 18, 24, 0.56)"),
    ("surface_strong", "rgba(22, 24, 30, 0.72)"),
    ("control", "rgba(255, 255, 255, 0.10)"),
    ("control_hover", "rgba(255, 255, 255, 0.16)"),
    ("control_active", "rgba(255, 255, 255, 0.22)"),
    ("well", "rgba(0, 0, 0, 0.24)"),
    ("hairline", "rgba(255, 255, 255, 0.12)"),
    ("border_color", "rgba(255, 255, 255, 0.16)"),
    ("edge", "rgba(255, 255, 255, 0.26)"),
    ("lensing", "rgba(255, 255, 255, 0.06)"),
    ("bloom", "rgba(255, 255, 255, 0.18)"),
    ("shadow_near", "rgba(0, 0, 0, 0.30)"),
    ("shadow_far", "rgba(0, 0, 0, 0.48)"),
    ("well_shadow", "rgba(0, 0, 0, 0.34)"),
    ("well_ring", "rgba(255, 255, 255, 0.07)"),
    ("well_light", "rgba(255, 255, 255, 0.07)"),
    ("accent", "#f4f3ee"),
    ("accent_top", "#f9f8f5"),
    ("accent_ink", "#101214"),
    ("accent_shadow", "rgba(244, 243, 238, 0.24)"),
    ("accent_ring", "rgba(244, 243, 238, 0.32)"),
    ("focus", "#f4f3ee"),
    ("focus_glow", "rgba(244, 243, 238, 0.24)"),
    ("seg_thumb", "rgba(255, 255, 255, 0.20)"),
    ("ambient_one", "rgba(92, 128, 255, 0.34)"),
    ("ambient_two", "rgba(168, 140, 255, 0.26)"),
    ("ambient_three", "rgba(67, 214, 176, 0.20)"),
    ("success", "#4ade80"),
];

const LIGHT_TOKENS: [(&str, &str); 32] = [
    ("window_bg", "#f4f2ec"),
    ("window_bg_end", "#f8f4ec"),
    ("text", "#111315"),
    ("muted", "#3f4541"),
    ("surface", "rgba(255, 255, 255, 0.66)"),
    ("surface_strong", "rgba(252, 252, 253, 0.82)"),
    ("control", "rgba(255, 255, 255, 0.52)"),
    ("control_hover", "rgba(255, 255, 255, 0.70)"),
    ("control_active", "rgba(255, 255, 255, 0.82)"),
    ("well", "rgba(24, 32, 44, 0.075)"),
    ("hairline", "rgba(24, 32, 44, 0.10)"),
    ("border_color", "rgba(24, 32, 44, 0.12)"),
    ("edge", "rgba(255, 255, 255, 0.92)"),
    ("lensing", "rgba(255, 255, 255, 0.36)"),
    ("bloom", "rgba(255, 255, 255, 0.65)"),
    ("shadow_near", "rgba(24, 32, 44, 0.08)"),
    ("shadow_far", "rgba(24, 32, 44, 0.18)"),
    ("well_shadow", "rgba(24, 32, 44, 0.12)"),
    ("well_ring", "rgba(24, 32, 44, 0.06)"),
    ("well_light", "rgba(255, 255, 255, 0.60)"),
    ("accent", "#151719"),
    ("accent_top", "#36383a"),
    ("accent_ink", "#f9f8f3"),
    ("accent_shadow", "rgba(21, 23, 25, 0.30)"),
    ("accent_ring", "rgba(21, 23, 25, 0.24)"),
    ("focus", "#151719"),
    ("focus_glow", "rgba(21, 23, 25, 0.18)"),
    ("seg_thumb", "rgba(255, 255, 255, 0.94)"),
    ("ambient_one", "rgba(116, 160, 255, 0.32)"),
    ("ambient_two", "rgba(255, 166, 150, 0.26)"),
    ("ambient_three", "rgba(80, 205, 180, 0.24)"),
    ("success", "#1e7a46"),
];

const BASE_CSS: &str = r##"
window {
  background-color: @window_bg;
  background-image:
    radial-gradient(circle at 8% 4%, @ambient_one, transparent 42%),
    radial-gradient(circle at 92% 10%, @ambient_two, transparent 38%),
    radial-gradient(circle at 78% 96%, @ambient_three, transparent 44%),
    linear-gradient(160deg, @window_bg 0%, @window_bg_end 100%);
  color: @text;
}

paned.workspace > separator {
  background-color: transparent;
  background-image: none;
  border: none;
  min-width: 10px;
}

paned.workspace > separator:hover {
  background-color: @hairline;
}

/* The split-screen separator must be visible and draggable: a
   hairline that brightens on hover, with a wide handle. */
paned.split-paned > separator {
  background-color: @hairline;
  background-image: none;
  border: none;
  min-width: 8px;
}

paned.split-paned > separator:hover {
  background-color: @accent_ring;
}

.sidebar,
.stage {
  background-color: @surface;
  background-image: linear-gradient(165deg, @bloom 0%, transparent 44%);
  border: 1px solid @border_color;
  border-radius: 26px;
  box-shadow:
    inset 0 1px 0 @edge,
    inset 0 0 20px @lensing,
    0 1px 2px @shadow_near,
    0 22px 56px -18px @shadow_far;
}

.sidebar {
  padding: 16px;
}

.stage {
  padding: 0;
  background-color: @surface_strong;
}

.brand-mark {
  min-width: 34px;
  min-height: 34px;
  padding: 0;
  border-radius: 999px;
  background-color: @accent;
  background-image: linear-gradient(180deg, @accent_top 0%, @accent 100%);
  color: @accent_ink;
  font-size: 16px;
  font-weight: 700;
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.45),
    0 1px 2px @shadow_near,
    0 8px 20px -8px @accent_shadow;
}

.brand {
  color: @text;
  font-size: 22px;
  font-weight: 700;
}

.subtitle {
  color: @muted;
  font-size: 12px;
  font-weight: 500;
}

.account-button,
.primary-button,
.segment-button {
  background-image: none;
  border: 1px solid transparent;
  transition:
    background-color 160ms ease-out,
    box-shadow 200ms ease-out,
    color 160ms ease-out;
}

.account-button {
  background-color: @control;
  color: @text;
  border-radius: 999px;
  padding: 10px 14px;
  font-weight: 600;
  box-shadow:
    inset 0 1px 0 @edge,
    0 1px 2px @shadow_near,
    0 8px 20px -12px @shadow_far;
}

.account-button:hover {
  background-color: @control_hover;
  box-shadow:
    inset 0 1px 0 @edge,
    0 2px 4px @shadow_near,
    0 12px 26px -12px @shadow_far;
}

.account-button:active {
  background-color: @control_active;
}

.account-button.active-account {
  background-color: @control_hover;
  font-weight: 700;
  box-shadow:
    inset 0 1px 0 @edge,
    0 0 0 1px @accent_ring,
    0 10px 24px -12px @shadow_far;
}

.account-icon-button {
  min-width: 26px;
  min-height: 26px;
  padding: 0;
  border-radius: 999px;
  background-color: transparent;
  background-image: none;
  color: @muted;
  border: 1px solid transparent;
  font-size: 14px;
  font-weight: 600;
}

.account-icon-button:hover {
  background-color: @control_hover;
  color: @text;
}

.account-icon-button:active {
  background-color: @control_active;
}

.secondary-button {
  background-color: @control;
  background-image: none;
  color: @text;
  border: 1px solid transparent;
  border-radius: 999px;
  padding: 8px 12px;
  font-size: 12px;
  font-weight: 600;
  box-shadow: inset 0 1px 0 @edge;
}

.secondary-button:hover {
  background-color: @control_hover;
}

.secondary-button:active {
  background-color: @control_active;
}

.form-error {
  color: @muted;
  font-size: 11px;
  font-weight: 600;
}

.primary-button {
  background-color: @accent;
  background-image: linear-gradient(180deg, @accent_top 0%, @accent 100%);
  color: @accent_ink;
  border-radius: 999px;
  padding: 11px 18px;
  font-weight: 700;
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.45),
    inset 0 -12px 18px -14px rgba(255, 255, 255, 0.35),
    0 1px 2px @shadow_near,
    0 12px 28px -10px @accent_shadow;
}

.primary-button:hover {
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.55),
    inset 0 -12px 18px -14px rgba(255, 255, 255, 0.40),
    0 2px 4px @shadow_near,
    0 16px 34px -10px @accent_shadow;
}

.primary-button:active {
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.35),
    inset 0 2px 5px @shadow_near,
    0 1px 2px @shadow_near;
}









.empty-card {
  background-color: @surface;
  background-image: linear-gradient(165deg, @bloom 0%, transparent 46%);
  border: 1px solid @border_color;
  border-radius: 26px;
  padding: 30px 34px;
  box-shadow:
    inset 0 1px 0 @edge,
    inset 0 0 20px @lensing,
    0 1px 2px @shadow_near,
    0 18px 44px -16px @shadow_far;
}

.empty-state {
  color: @muted;
  font-size: 15px;
  font-weight: 500;
}


/* Transient status pill floating over the bottom of the page.
   There is no permanent status bar any more: the pill appears
   when the status text changes and hides itself after a few
   seconds. */
.status-overlay {
  background-color: @surface_strong;
  background-image: linear-gradient(180deg, @bloom 0%, transparent 60%);
  border: 1px solid @border_color;
  border-radius: 999px;
  padding: 7px 16px;
  box-shadow:
    inset 0 1px 0 @edge,
    0 1px 2px @shadow_near,
    0 10px 28px -10px @shadow_far;
}

/* Find-in-page bar floating over the top of the page, shown
   only while Ctrl+F is active. */
.find-overlay {
  background-color: @surface_strong;
  background-image: linear-gradient(180deg, @bloom 0%, transparent 50%);
  border: 1px solid @border_color;
  border-radius: 999px;
  padding: 6px;
  box-shadow:
    inset 0 1px 0 @edge,
    0 1px 2px @shadow_near,
    0 14px 32px -16px @shadow_far;
}

.status {
  color: @muted;
  font-size: 11px;
  font-weight: 500;
}

.section-label {
  color: @muted;
  font-size: 11px;
  font-weight: 700;
}

.tools-panel {
  padding: 2px;
}

.sidebar-divider {
  background-color: @hairline;
  background-image: none;
  min-height: 1px;
  border: none;
}

.segmented {
  background-color: @well;
  border: 1px solid transparent;
  border-radius: 999px;
  padding: 4px;
  box-shadow:
    inset 0 1px 2px @well_shadow,
    inset 0 0 0 1px @well_ring,
    inset 0 -1px 0 @well_light;
}

.segment-button {
  background-color: transparent;
  color: @muted;
  border-radius: 999px;
  min-height: 0;
  min-width: 0;
  padding: 7px 8px;
  font-size: 12px;
  font-weight: 600;
  box-shadow: none;
  text-shadow: none;
}

.segment-button:hover {
  background-color: @control;
  color: @text;
}

.segment-button:checked {
  background-color: @seg_thumb;
  color: @text;
  font-weight: 700;
  box-shadow:
    inset 0 1px 0 @edge,
    0 1px 3px @shadow_near,
    0 3px 10px -3px @shadow_far;
}

/* Account rows: one clean row per account — avatar initial, name,
   pin badge and an isolated-profile dot. Actions live in the ⋯ menu,
   not as six crowded icon buttons. */
.account-row {
  border-radius: 14px;
  padding: 2px;
}

.account-row:hover {
  background-color: @control;
}

.account-avatar {
  min-width: 28px;
  min-height: 28px;
  padding: 0;
  border-radius: 999px;
  background-color: @control;
  background-image: none;
  color: @text;
  font-size: 13px;
  font-weight: 700;
  box-shadow: inset 0 0 0 1px @border_color;
}

.account-pin {
  color: @muted;
  font-size: 11px;
}

.status-dot {
  color: @success;
  font-size: 9px;
}

.account-menu-button {
  min-width: 32px;
  min-height: 32px;
  padding: 0;
  border-radius: 999px;
  background-color: transparent;
  background-image: none;
  color: @muted;
  border: 1px solid transparent;
  font-size: 16px;
  font-weight: 700;
}

.account-menu-button:hover {
  background-color: @control_hover;
  color: @text;
}

.menu-item-button {
  background-color: transparent;
  background-image: none;
  color: @text;
  border: 1px solid transparent;
  border-radius: 8px;
  padding: 8px 12px;
  font-size: 13px;
  font-weight: 600;
  box-shadow: none;
}

.menu-item-button:hover {
  background-color: @control_hover;
}

.menu-item-button:active {
  background-color: @control_active;
}

/* Tabs: the active tab is unmistakable, the close target is 28px,
   and + Tab sits on the same baseline. */
.tab-button {
  background-color: @control;
  background-image: none;
  color: @muted;
  border: 1px solid transparent;
  border-radius: 999px;
  padding: 6px 12px;
  font-size: 12px;
  font-weight: 600;
  box-shadow: none;
}

.tab-button:hover {
  background-color: @control_hover;
  color: @text;
}

.tab-button.tab-active {
  background-color: @control_hover;
  color: @text;
  font-weight: 700;
  box-shadow:
    inset 0 1px 0 @edge,
    0 0 0 1px @accent_ring;
}

.tab-close-button {
  min-width: 28px;
  min-height: 28px;
  padding: 0;
  border-radius: 999px;
  background-color: transparent;
  background-image: none;
  color: @muted;
  border: 1px solid transparent;
  font-size: 14px;
  font-weight: 700;
}

.tab-close-button:hover {
  background-color: @control_hover;
  color: @text;
}

.tab-new-button {
  background-color: transparent;
  background-image: none;
  color: @muted;
  border: 1px dashed @border_color;
  border-radius: 999px;
  padding: 6px 12px;
  font-size: 12px;
  font-weight: 600;
  box-shadow: none;
}

.tab-new-button:hover {
  background-color: @control_hover;
  color: @text;
}

/* Disabled navigation is visibly dimmed, never clickable-looking. */


.empty-title {
  color: @text;
  font-size: 18px;
  font-weight: 700;
}

.empty-hint {
  color: @muted;
  font-size: 13px;
  font-weight: 500;
}

button:focus-visible,
togglebutton:focus-visible,
entry:focus-visible {
  outline: 2px solid @focus;
  outline-offset: 2px;
}

/* Group filter / split picker dropdowns: the button and its
   popover list follow the app palette in both themes, so the
   field never renders as a white native control in dark mode. */
.group-filter {
  background-color: @surface_strong;
  background-image: none;
  color: @text;
}

/* The button (DropDown) and the entry (ComboBoxText) inside a
   .group-filter field are separate child widgets: they need
   background-image: none, otherwise Adwaita's gradient paints
   a white field over the themed background in dark mode — which
   left white text on a white field. */
.group-filter button,
.group-filter entry {
  background-color: @surface_strong;
  background-image: none;
  color: @text;
}

.group-filter entry selection {
  background-color: @control_active;
  color: @text;
}

dropdown popover {
  background-color: @surface_strong;
  color: @text;
}

dropdown popover label {
  color: @text;
}

/* Status pill close button, and important activity rows. */
.status-close-button {
  min-width: 24px;
  min-height: 24px;
  padding: 0;
  border-radius: 999px;
  background-color: transparent;
  background-image: none;
  color: @muted;
  border: 1px solid transparent;
  font-size: 14px;
  font-weight: 700;
}

.status-close-button:hover {
  background-color: @control_hover;
  color: @text;
}

.activity-important {
  font-weight: 700;
}
"##;

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib::prelude::ToVariant;

    #[derive(Clone, Copy)]
    struct Rgba {
        r: f64,
        g: f64,
        b: f64,
        a: f64,
    }

    fn parse_color(value: &str) -> Rgba {
        if let Some(hex) = value.strip_prefix('#') {
            let channel = |index: usize| {
                u8::from_str_radix(&hex[index..index + 2], 16).expect("valid hex color") as f64
            };
            Rgba {
                r: channel(0),
                g: channel(2),
                b: channel(4),
                a: 1.0,
            }
        } else {
            let inner = value
                .strip_prefix("rgba(")
                .and_then(|value| value.strip_suffix(')'))
                .expect("supported color syntax");
            let parts: Vec<f64> = inner
                .split(',')
                .map(|part| part.trim().parse::<f64>().expect("numeric channel"))
                .collect();
            assert_eq!(parts.len(), 4, "rgba() should have four channels");
            Rgba {
                r: parts[0],
                g: parts[1],
                b: parts[2],
                a: parts[3],
            }
        }
    }

    fn token(theme: EffectiveTheme, name: &str) -> Rgba {
        let (_, value) = color_tokens(theme)
            .iter()
            .find(|(key, _)| *key == name)
            .unwrap_or_else(|| panic!("missing token {name}"));
        parse_color(value)
    }

    fn over(top: Rgba, bottom: Rgba) -> Rgba {
        let alpha = top.a + bottom.a * (1.0 - top.a);
        if alpha == 0.0 {
            return Rgba {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
        }
        Rgba {
            r: (top.r * top.a + bottom.r * bottom.a * (1.0 - top.a)) / alpha,
            g: (top.g * top.a + bottom.g * bottom.a * (1.0 - top.a)) / alpha,
            b: (top.b * top.a + bottom.b * bottom.a * (1.0 - top.a)) / alpha,
            a: alpha,
        }
    }

    fn luminance(color: Rgba) -> f64 {
        let linear = |channel: f64| {
            let value = channel / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    fn contrast(first: Rgba, second: Rgba) -> f64 {
        let high = luminance(first).max(luminance(second));
        let low = luminance(first).min(luminance(second));
        (high + 0.05) / (low + 0.05)
    }

    #[test]
    fn resolves_light_dark_and_system_preferences() {
        assert_eq!(
            resolve_theme(ThemePreference::Light, true),
            EffectiveTheme::Light
        );
        assert_eq!(
            resolve_theme(ThemePreference::Dark, false),
            EffectiveTheme::Dark
        );
        assert_eq!(
            resolve_theme(ThemePreference::System, true),
            EffectiveTheme::Dark
        );
        assert_eq!(
            resolve_theme(ThemePreference::System, false),
            EffectiveTheme::Light
        );
    }

    #[test]
    fn css_contains_palette_and_glass_rules_for_both_themes() {
        let light = css_for(EffectiveTheme::Light);
        let dark = css_for(EffectiveTheme::Dark);
        assert!(light.contains("@define-color window_bg #f4f2ec;"));
        assert!(light.contains("@define-color text #111315;"));
        assert!(dark.contains("@define-color window_bg #080a0b;"));
        assert!(dark.contains("@define-color text #f7f6f1;"));
        assert_ne!(light, dark);
        for css in [&light, &dark] {
            assert!(css.contains(".segment-button:checked"));
            assert!(css.contains(".account-button"));
            assert!(css.contains(".account-icon-button"));
            assert!(css.contains(".account-menu-button"));
            assert!(css.contains(".menu-item-button"));
            assert!(css.contains(".tab-button"));
            assert!(css.contains(".tab-button.tab-active"));
            assert!(css.contains(".tab-close-button"));
            assert!(css.contains(".status-overlay"));
            assert!(css.contains(".find-overlay"));
            assert!(css.contains("paned.split-paned > separator"));
            assert!(css.contains(".group-filter"));
            assert!(css.contains(".status-close-button"));
            assert!(!css.contains(".toolbar"));
            assert!(!css.contains(".status-bar"));
            assert!(!css.contains("address-entry"));
            assert!(!css.contains(".nav-button"));
        }
    }

    #[test]
    fn both_palettes_stay_readable_over_ambient_glass() {
        for theme in [EffectiveTheme::Light, EffectiveTheme::Dark] {
            let text = token(theme, "text");
            let muted = token(theme, "muted");
            let window_bg = token(theme, "window_bg");
            let surface = token(theme, "surface");
            let control = token(theme, "control");
            let well = token(theme, "well");

            for ambient in ["ambient_one", "ambient_two", "ambient_three"] {
                let backdrop = over(token(theme, ambient), window_bg);
                let panel = over(surface, backdrop);
                let button = over(control, panel);
                let field = over(well, panel);
                assert!(
                    contrast(text, panel) >= 4.5,
                    "{theme:?} text contrast on {ambient}: {}",
                    contrast(text, panel)
                );
                assert!(
                    contrast(muted, panel) >= 4.5,
                    "{theme:?} muted contrast on {ambient}: {}",
                    contrast(muted, panel)
                );
                assert!(
                    contrast(text, button) >= 4.5,
                    "{theme:?} button text contrast: {}",
                    contrast(text, button)
                );
                assert!(
                    contrast(text, field) >= 4.5,
                    "{theme:?} field text contrast: {}",
                    contrast(text, field)
                );
            }

            let accent = token(theme, "accent");
            let accent_top = token(theme, "accent_top");
            let accent_ink = token(theme, "accent_ink");
            assert!(contrast(accent_ink, accent) >= 4.5);
            assert!(contrast(accent_ink, accent_top) >= 4.5);
        }
    }

    #[test]
    fn portal_color_scheme_unwraps_nested_variants() {
        let nested = 1u32.to_variant().to_variant().to_variant();
        assert_eq!(portal_theme::parse_color_scheme(&nested), Some(true));
        assert_eq!(
            portal_theme::parse_color_scheme(&2u32.to_variant().to_variant()),
            Some(false)
        );
        assert_eq!(portal_theme::parse_color_scheme(&0u32.to_variant()), None);
        assert_eq!(portal_theme::parse_color_scheme(&"dark".to_variant()), None);
    }

    #[test]
    fn portal_setting_changed_ignores_unrelated_keys() {
        let value = 1u32.to_variant().to_variant();
        let matching = ("org.freedesktop.appearance", "color-scheme", value.clone()).to_variant();
        assert_eq!(portal_theme::parse_setting_changed(&matching), Some(true));
        let other = ("org.freedesktop.appearance", "accent-color", value).to_variant();
        assert_eq!(portal_theme::parse_setting_changed(&other), None);
    }
}
