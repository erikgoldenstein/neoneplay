use gpui::{
    AnimationExt, ClipboardItem, Context, InteractiveElement, ParentElement, Styled, Window, div,
    prelude::*, px, rgba,
};
use neoneplay_auth::AuthMethod;
use neoneplay_core::{CanvasDocument, FieldDiffKind, RequestStatus};
use neoneplay_ontology::OntologyVersion;

use crate::icons::{Icon, icon_px};
use crate::selectable_text::selectable_text;
use crate::shadcn::{
    BadgeVariant, ButtonVariant, badge, button, card, empty_state, field, muted_box,
    section_header, separator, switch_row, tab_trigger, tabs_list,
};
use crate::state::{HistoryViewMode, MenuTab, WorkflowSubTab, export_canvas_document};
use crate::theme::{parse_hex_color, transition_200ms};
use crate::{NeonePlayApp, ServerAuthKind};

const PRESET_COLORS: &[&str] = &[
    "#E11D48", "#F59E0B", "#14B8A6", "#8B5CF6", "#3B82F6", "#10B981", "#F97316", "#EC4899",
];

impl NeonePlayApp {
    /// Single unified shadcn/ui-styled Menu dialog with ordered, human-intuitive tabs
    /// and true 200ms enter, exit, and tab-switch transitions.
    pub fn render_unified_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let is_closing = self.active_menu.is_none() && self.closing_menu.is_some();
        let active_tab = self
            .active_menu
            .or(self.closing_menu)
            .unwrap_or(MenuTab::Servers);
        let menu_seq = self.menu_anim_seq;
        let tab_seq = self.tab_anim_seq;

        // Sliding active-tab highlight bar (uniform tab width -> indicator glides smoothly in 200ms!)
        const TAB_W: f32 = 105.0;
        const TAB_GAP: f32 = 4.0;
        const TAB_PAD: f32 = 4.0;
        let active_idx = MenuTab::ALL
            .iter()
            .position(|t| *t == active_tab)
            .unwrap_or(0);
        let prev_idx = MenuTab::ALL
            .iter()
            .position(|t| *t == self.prev_menu_tab)
            .unwrap_or(active_idx);
        let from_x = TAB_PAD + (prev_idx as f32) * (TAB_W + TAB_GAP);
        let to_x = TAB_PAD + (active_idx as f32) * (TAB_W + TAB_GAP);

        let sliding_tab_bar = div()
            .relative()
            .p(px(TAB_PAD))
            .rounded_lg()
            .bg(theme.pill_bg)
            .flex()
            .items_center()
            .gap(px(TAB_GAP))
            // Sliding elevated highlight pill behind the active tab
            .child(
                div()
                    .absolute()
                    .top(px(TAB_PAD))
                    .bottom(px(TAB_PAD))
                    .w(px(TAB_W))
                    .rounded_md()
                    .bg(theme.card_bg)
                    .shadow_sm()
                    .with_animation(
                        gpui::ElementId::Name(format!("tab-slider-{tab_seq}").into()),
                        transition_200ms(),
                        move |pill, t| pill.left(px(from_x + (to_x - from_x) * t)),
                    ),
            )
            // Interactive tab triggers rendered cleanly on top of the sliding pill
            .children(MenuTab::ALL.into_iter().map(|tab| {
                let is_active = tab == active_tab;
                let label = match tab {
                    MenuTab::Servers if !self.config.servers.is_empty() => {
                        format!("Servers ({})", self.config.servers.len())
                    }
                    MenuTab::History if !self.hub.history_feed.is_empty() => {
                        format!("History ({})", self.hub.history_feed.len())
                    }
                    MenuTab::Workflows if !self.hub.action_requests.is_empty() => {
                        format!("Workflows ({})", self.hub.action_requests.len())
                    }
                    _ => tab.label().to_string(),
                };
                div()
                    .id(gpui::ElementId::Name(format!("menu-tab-{:?}", tab).into()))
                    .relative()
                    .cursor_pointer()
                    .w(px(TAB_W))
                    .py_1()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .font_weight(if is_active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if is_active {
                        theme.text_primary
                    } else {
                        theme.text_muted
                    })
                    .hover(|s| s.text_color(theme.text_primary))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.switch_menu_tab(tab, cx);
                    }))
                    .child(label)
            }));

        let body = match active_tab {
            MenuTab::Servers => self.render_tab_servers(window, cx).into_any_element(),
            MenuTab::Create => self.render_tab_create(window, cx).into_any_element(),
            MenuTab::Events => self.render_tab_events(window, cx).into_any_element(),
            MenuTab::History => self.render_tab_history(window, cx).into_any_element(),
            MenuTab::Workflows => self.render_tab_workflows(window, cx).into_any_element(),
            MenuTab::Ontologies => self.render_tab_ontologies(window, cx).into_any_element(),
            MenuTab::Workspace => self.render_tab_workspace(window, cx).into_any_element(),
            MenuTab::UiSettings => self.render_tab_ui_settings(window, cx).into_any_element(),
        };

        // Backdrop + fixed-size centered shadcn Dialog shell (always 920x680, scrollable body, 200ms enter & exit)
        div()
            .id("unified-menu-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(rgba(0x09090b88))
            .flex()
            .items_center()
            .justify_center()
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_pinch(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_menu(cx);
                }),
            )
            .child(
                div()
                    .id("unified-menu-dialog-frame")
                    .w(px(920.0))
                    .h(px(680.0))
                    .rounded_xl()
                    .bg(theme.modal_bg)
                    .border_1()
                    .border_color(theme.card_border)
                    .border_t_1()
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Dialog Header
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_5()
                            .pt_4()
                            .pb_3()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_start()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .child(active_tab.label()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted)
                                                    .child(active_tab.subtitle()),
                                            ),
                                    )
                                    .child(button(
                                        "menu-close-btn",
                                        "Close",
                                        ButtonVariant::Ghost,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.close_menu(cx);
                                        }),
                                    )),
                            )
                            // Single shadcn segmented TabsList with 200ms sliding highlight
                            .child(sliding_tab_bar),
                    )
                    .child(separator(theme))
                    // Scrollable Tab Content Area (fixed modal height -> smooth vertical scroll + 200ms tab transition)
                    .child(
                        div()
                            .id("unified-menu-scroll-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p_5()
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap_5()
                                    .child(body)
                                    .with_animation(
                                        gpui::ElementId::Name(
                                            format!("tab-anim-{tab_seq}").into(),
                                        ),
                                        transition_200ms(),
                                        |el, t| el.opacity(t).mt(px((1.0 - t) * 10.0)),
                                    ),
                            ),
                    )
                    .with_animation(
                        gpui::ElementId::Name(format!("menu-dialog-anim-{menu_seq}").into()),
                        transition_200ms(),
                        move |el, t| {
                            let progress = if is_closing { 1.0 - t } else { t };
                            el.opacity(progress).mt(px((1.0 - progress) * 16.0))
                        },
                    ),
            )
            .with_animation(
                gpui::ElementId::Name(format!("menu-backdrop-anim-{menu_seq}").into()),
                transition_200ms(),
                move |el, t| {
                    let progress = if is_closing { 1.0 - t } else { t };
                    el.opacity(progress)
                },
            )
    }

    // -----------------------------------------------------------------------
    // Tab 1: Servers (Persistent Connections, Auth/SSO, Discovery & Ontologies)
    // -----------------------------------------------------------------------
    fn render_tab_servers(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let servers = self.config.servers.clone();

        div()
            .flex()
            .flex_col()
            .gap_5()
            // Saved Connections Card
            .child(
                card(theme)
                    .child(section_header(
                        theme,
                        "Connected ONE Record Servers",
                        "Connections persist across restarts. Click Discover to inspect API & ontology versions.",
                    ))
                    .when(servers.is_empty(), |el| {
                        el.child(empty_state(
                            theme,
                            "No servers configured",
                            "Add a NE:ONE or ONE Record server below to get started.",
                        ))
                    })
                    .children(servers.into_iter().map(|srv| {
                        let sid = srv.id;
                        let is_oidc = matches!(srv.auth_method, AuthMethod::OidcPkce { .. });
                        let creds = self.client.token_manager().get_credentials(sid);
                        let (auth_label, auth_variant) = match &srv.auth_method {
                            AuthMethod::None => ("No Auth", BadgeVariant::Secondary),
                            AuthMethod::StaticBearer => (
                                if creds.static_token.is_some() {
                                    "Static Bearer"
                                } else {
                                    "Missing Token"
                                },
                                BadgeVariant::Accent,
                            ),
                            AuthMethod::OAuth2ClientCredentials { .. } => (
                                if creds.token_state.is_valid() {
                                    "Client Creds · Active"
                                } else {
                                    "Client Creds · Auto"
                                },
                                BadgeVariant::Success,
                            ),
                            AuthMethod::OidcPkce { .. } => (
                                if creds.token_state.is_valid() {
                                    "SSO Active · Auto-Renew"
                                } else {
                                    "SSO Sign-in Needed"
                                },
                                if creds.token_state.is_valid() {
                                    BadgeVariant::Success
                                } else {
                                    BadgeVariant::Warning
                                },
                            ),
                            AuthMethod::TokenExchange { .. } => {
                                ("Token Exchange", BadgeVariant::Accent)
                            }
                            AuthMethod::SharedProfile { .. } => {
                                ("Shared Profile", BadgeVariant::Secondary)
                            }
                        };

                        let onts = srv
                            .server_info
                            .as_ref()
                            .map(|i| i.supported_ontologies.clone())
                            .unwrap_or_default();

                        muted_box(theme)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .child(
                                                div()
                                                    .size(px(12.0))
                                                    .rounded_full()
                                                    .bg(parse_hex_color(&srv.color)),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .text_sm()
                                                                    .font_weight(
                                                                        gpui::FontWeight::SEMIBOLD,
                                                                    )
                                                                    .child(selectable_text(
                                                                        format!("srv-org-{sid}"),
                                                                        srv.org_name.clone(),
                                                                    )),
                                                            )
                                                            .child(badge(
                                                                auth_label,
                                                                auth_variant,
                                                                theme,
                                                            ))
                                                            .child(badge(
                                                                if srv.use_proxy {
                                                                    "Proxy"
                                                                } else {
                                                                    "Direct"
                                                                },
                                                                BadgeVariant::Outline,
                                                                theme,
                                                            )),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(theme.text_muted)
                                                            .child(selectable_text(
                                                                format!("srv-url-{sid}"),
                                                                srv.base_url.clone(),
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .when(is_oidc, |el| {
                                                el.child(button(
                                                    gpui::ElementId::Name(
                                                        format!("sso-{sid}").into(),
                                                    ),
                                                    "SSO Login",
                                                    ButtonVariant::Chip { active: true },
                                                    theme,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.trigger_sso_login(sid, cx);
                                                    }),
                                                ))
                                            })
                                            .child(button(
                                                gpui::ElementId::Name(format!("disc-{sid}").into()),
                                                "Discover",
                                                ButtonVariant::Outline,
                                                theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.discover_server(sid, cx);
                                                }),
                                            ))
                                            .child(button(
                                                gpui::ElementId::Name(
                                                    format!("rm-srv-{sid}").into(),
                                                ),
                                                "Remove",
                                                ButtonVariant::Destructive,
                                                theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.delete_server(sid, cx);
                                                }),
                                            )),
                                    ),
                            )
                            // Per-server ontologies row
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child("Ontologies:"),
                                    )
                                    .children(if onts.is_empty() {
                                        vec![badge(
                                            "Not discovered yet",
                                            BadgeVariant::Outline,
                                            theme,
                                        )]
                                    } else {
                                        onts.into_iter()
                                            .map(|o| {
                                                let short = o
                                                    .trim_start_matches(
                                                        "https://onerecord.iata.org/ns/",
                                                    )
                                                    .to_string();
                                                badge(short, BadgeVariant::Accent, theme)
                                            })
                                            .collect()
                                    }),
                            )
                    })),
            )
            // Add New Server Card
            .child(
                card(theme)
                    .child(section_header(
                        theme,
                        "Add Server Connection",
                        "Configure endpoint, card accent color, proxy routing, and authentication.",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                div().flex_1().child(field(
                                    theme,
                                    "Organization Name",
                                    self.server_form.org_name.clone(),
                                )),
                            )
                            .child(
                                div().flex_1().child(field(
                                    theme,
                                    "Server Base URL",
                                    self.server_form.base_url.clone(),
                                )),
                            ),
                    )
                    // Color swatches + Switches
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child("Card Color:"),
                                    )
                                    .children(PRESET_COLORS.iter().map(|hex| {
                                        let hex_str = (*hex).to_string();
                                        let active = self.server_form.color == *hex;
                                        div()
                                            .id(gpui::ElementId::Name(format!("col-{hex}").into()))
                                            .cursor_pointer()
                                            .size(px(18.0))
                                            .rounded_full()
                                            .bg(parse_hex_color(hex))
                                            .border_2()
                                            .border_color(if active {
                                                theme.text_primary
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.server_form.color = hex_str.clone();
                                                cx.notify();
                                            }))
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_4()
                                    .child(switch_row(
                                        "toggle-use-proxy",
                                        "Route via Proxy",
                                        self.server_form.use_proxy,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.server_form.use_proxy =
                                                !this.server_form.use_proxy;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(switch_row(
                                        "toggle-auto-accept",
                                        "Auto-Accept PATCH",
                                        self.server_form.auto_accept,
                                        theme,
                                        cx.listener(|this, _, _, cx| {
                                            this.server_form.auto_accept =
                                                !this.server_form.auto_accept;
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    )
                    // Auth Method segmented selector
                    .child(tabs_list(
                        theme,
                        [
                            ServerAuthKind::None,
                            ServerAuthKind::StaticBearer,
                            ServerAuthKind::ClientCredentials,
                            ServerAuthKind::OidcPkceSso,
                        ]
                        .into_iter()
                        .map(|kind| {
                            tab_trigger(
                                gpui::ElementId::Name(format!("auth-{:?}", kind).into()),
                                kind.label(),
                                self.server_form.auth_kind == kind,
                                theme,
                                cx.listener(move |this, _, _, cx| {
                                    this.server_form.auth_kind = kind;
                                    cx.notify();
                                }),
                            )
                        })
                        .collect(),
                    ))
                    .when(
                        self.server_form.auth_kind == ServerAuthKind::StaticBearer,
                        |el| {
                            el.child(field(
                                theme,
                                "Bearer Token",
                                self.server_form.static_token.clone(),
                            ))
                        },
                    )
                    .when(
                        self.server_form.auth_kind == ServerAuthKind::ClientCredentials,
                        |el| {
                            el.child(field(
                                theme,
                                "Token Endpoint URL",
                                self.server_form.token_url.clone(),
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(div().flex_1().child(field(
                                        theme,
                                        "Client ID",
                                        self.server_form.client_id.clone(),
                                    )))
                                    .child(div().flex_1().child(field(
                                        theme,
                                        "Client Secret",
                                        self.server_form.client_secret.clone(),
                                    ))),
                            )
                            .child(field(theme, "Scopes", self.server_form.scopes.clone()))
                        },
                    )
                    .when(
                        self.server_form.auth_kind == ServerAuthKind::OidcPkceSso,
                        |el| {
                            el.child(field(
                                theme,
                                "OIDC Broker Issuer URL",
                                self.server_form.issuer_url.clone(),
                            ))
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(div().flex_1().child(field(
                                        theme,
                                        "Client ID",
                                        self.server_form.client_id.clone(),
                                    )))
                                    .child(div().flex_1().child(field(
                                        theme,
                                        "SAML Broker IdP Hint (optional)",
                                        self.server_form.idp_hint.clone(),
                                    ))),
                            )
                            .child(field(theme, "Scopes", self.server_form.scopes.clone()))
                        },
                    )
                    .child(
                        div().flex().justify_end().child(button(
                            "save-server-btn",
                            "Save Server Connection",
                            ButtonVariant::Primary,
                            theme,
                            cx.listener(|this, _, _, cx| {
                                this.save_server_from_form(cx);
                            }),
                        )),
                    ),
            )
    }

    // -----------------------------------------------------------------------
    // Tab 2: Create Logistics Object
    // -----------------------------------------------------------------------
    fn render_tab_create(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let filter = self
            .modal_forms
            .create_lo_filter
            .read(cx)
            .text()
            .to_lowercase();
        let class_names: Vec<String> = self
            .ontology
            .sorted_logistics_object_class_names()
            .iter()
            .filter(|name| filter.is_empty() || name.to_lowercase().contains(&filter))
            .take(30)
            .cloned()
            .collect();
        let servers = self.config.servers.clone();

        card(theme)
            .child(section_header(
                theme,
                "Choose Logistics Object Class",
                "Includes all classes from your active ONE Record & custom extension ontologies.",
            ))
            .child(field(
                theme,
                "Filter Classes",
                self.modal_forms.create_lo_filter.clone(),
            ))
            .child(
                muted_box(theme).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(class_names.into_iter().map(|name| {
                            let active = self.modal_forms.create_lo_class == name;
                            button(
                                gpui::ElementId::Name(format!("cls-{name}").into()),
                                name.clone(),
                                ButtonVariant::Chip { active },
                                theme,
                                cx.listener(move |this, _, _, cx| {
                                    this.modal_forms.create_lo_class = name.clone();
                                    cx.notify();
                                }),
                            )
                        })),
                ),
            )
            .child(separator(theme))
            .child(section_header(
                theme,
                "Target Server",
                "Select which configured ONE Record server will host the new object.",
            ))
            .when(servers.is_empty(), |el| {
                el.child(empty_state(
                    theme,
                    "No servers available",
                    "Switch to the Servers tab first to add a connection.",
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(servers.into_iter().map(|s| {
                        let sid = s.id;
                        let active = self.modal_forms.create_lo_server_id == Some(sid);
                        button(
                            gpui::ElementId::Name(format!("csrv-{sid}").into()),
                            s.org_name,
                            ButtonVariant::Chip { active },
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.modal_forms.create_lo_server_id = Some(sid);
                                cx.notify();
                            }),
                        )
                    })),
            )
            .child(
                div().flex().justify_end().child(button(
                    "submit-create-lo",
                    format!("Create cargo:{}", self.modal_forms.create_lo_class),
                    ButtonVariant::Primary,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.submit_create_lo(cx);
                    }),
                )),
            )
    }

    // -----------------------------------------------------------------------
    // Tab 3: Logistics Events & API 2.3.0 Bulk Events
    // -----------------------------------------------------------------------
    fn render_tab_events(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let selected_multi: Vec<String> = self.hub.selected_nodes.iter().cloned().collect();
        let is_bulk = selected_multi.len() > 1;
        let target_uris: Vec<String> = if is_bulk {
            selected_multi
        } else {
            self.hub
                .selected_lo_uri
                .clone()
                .map(|u| vec![u])
                .unwrap_or_default()
        };
        let events = self.hub.events.clone();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .when(!is_bulk, |el| {
                el.child(
                    card(theme)
                        .child(section_header(
                            theme,
                            format!("Recorded Events ({})", events.len()),
                            self.hub
                                .selected_lo_uri
                                .clone()
                                .unwrap_or_else(|| "Select a card on the canvas to inspect its events".into()),
                        ))
                        .when(events.is_empty(), |e| {
                            e.child(empty_state(
                                theme,
                                "No events loaded",
                                "Click Events on any Logistics Object card, or post a new event below.",
                            ))
                        })
                        .children(events.into_iter().take(10).map(|ev| {
                            muted_box(theme).child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(badge(ev.event_type, BadgeVariant::Accent, theme))
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .child(ev.event_name.unwrap_or_default()),
                                            )
                                            .when_some(ev.event_code, |c_el, code| {
                                                c_el.child(badge(code, BadgeVariant::Secondary, theme))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child(ev.event_date.unwrap_or_default()),
                                    ),
                            )
                        })),
                )
            })
            .child(
                card(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_header(
                                theme,
                                if is_bulk {
                                    format!("Post Bulk Logistics Event ({} selected LOs)", target_uris.len())
                                } else {
                                    "Post New Logistics Event".to_string()
                                },
                                "Supports standard LogisticsEvent and Cargo 3.3.0 StatusUpdateEvent.",
                            ))
                            .child(switch_row(
                                "toggle-sue",
                                "StatusUpdateEvent (3.3.0)",
                                self.modal_forms.event_is_status_update,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.modal_forms.event_is_status_update =
                                        !this.modal_forms.event_is_status_update;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().flex_1().child(field(
                                theme,
                                "Event Name",
                                self.modal_forms.event_name.clone(),
                            )))
                            .child(div().flex_1().child(field(
                                theme,
                                "Event Code (e.g. DEP, RCF, DLV)",
                                self.modal_forms.event_code.clone(),
                            ))),
                    )
                    .child(field(
                        theme,
                        "Recording Organization URI (optional)",
                        self.modal_forms.event_org_uri.clone(),
                    ))
                    .when(self.modal_forms.event_is_status_update, |el| {
                        el.child(
                            div()
                                .flex()
                                .gap_3()
                                .child(div().flex_1().child(field(
                                    theme,
                                    "Recorded Piece Count",
                                    self.modal_forms.event_piece_count.clone(),
                                )))
                                .child(div().flex_1().child(field(
                                    theme,
                                    "Transport Movement Reference",
                                    self.modal_forms.event_tm_ref.clone(),
                                ))),
                        )
                    })
                    .child(
                        div().flex().justify_end().child(button(
                            "submit-event-btn",
                            if is_bulk {
                                "Send Bulk Event (API 2.3.0)"
                            } else {
                                "Post Event"
                            },
                            ButtonVariant::Primary,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.submit_logistics_event(target_uris.clone(), cx);
                            }),
                        )),
                    ),
            )
    }

    // -----------------------------------------------------------------------
    // Tab 4: Unified History (Live Diff Feed, Selected Item Snapshots, Server Audit Trail)
    // -----------------------------------------------------------------------
    fn render_tab_history(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let mode = self.history_mode;
        let selected_uri = self.hub.selected_lo_uri.clone();

        let sub_tabs = tabs_list(
            theme,
            vec![
                tab_trigger(
                    "hist-sub-all",
                    format!("Live Feed ({})", self.hub.history_feed.len()),
                    mode == HistoryViewMode::AllOpenData,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.history_mode = HistoryViewMode::AllOpenData;
                        cx.notify();
                    }),
                ),
                tab_trigger(
                    "hist-sub-sel",
                    "Selected Item",
                    mode == HistoryViewMode::SelectedItem,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.history_mode = HistoryViewMode::SelectedItem;
                        cx.notify();
                    }),
                ),
                tab_trigger(
                    "hist-sub-audit",
                    "Server Audit Trail (?at=)",
                    mode == HistoryViewMode::ServerAuditTrail,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.history_mode = HistoryViewMode::ServerAuditTrail;
                        if let Some(u) = this.hub.selected_lo_uri.clone() {
                            this.load_audit_trail(u, cx);
                        }
                        cx.notify();
                    }),
                ),
            ],
        );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(sub_tabs)
                    .child(switch_row(
                        "hist-live-watch",
                        "Live Watch (8s poll)",
                        self.hub.live_watch_enabled,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_live_watch(cx);
                        }),
                    )),
            )
            .child(match mode {
                HistoryViewMode::AllOpenData | HistoryViewMode::SelectedItem => {
                    let selected_only = mode == HistoryViewMode::SelectedItem;
                    let entries: Vec<_> = self
                        .hub
                        .history_feed
                        .iter()
                        .filter(|e| {
                            !selected_only || selected_uri.as_deref() == Some(e.lo_uri.as_str())
                        })
                        .cloned()
                        .collect();
                    let snapshots = selected_uri
                        .as_deref()
                        .and_then(|u| self.nodes.get(u))
                        .map(|n| n.snapshots.clone())
                        .unwrap_or_default();

                    div()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            card(theme)
                                .child(section_header(
                                    theme,
                                    format!("Detected Field Changes ({})", entries.len()),
                                    "Live field-level diffs captured as open objects update.",
                                ))
                                .when(entries.is_empty(), |el| {
                                    el.child(empty_state(
                                        theme,
                                        "No live changes recorded yet",
                                        "Enable Live Watch or reload any open card to capture field diffs.",
                                    ))
                                })
                                .children(entries.into_iter().take(10).map(|entry| {
                                    muted_box(theme)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(badge(
                                                            entry.lo_type.clone(),
                                                            BadgeVariant::Accent,
                                                            theme,
                                                        ))
                                                        .child(badge(
                                                            entry.source.label(),
                                                            BadgeVariant::Secondary,
                                                            theme,
                                                        ))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(theme.text_muted)
                                                                .child(format!(
                                                                    "rv. {} → {}",
                                                                    entry
                                                                        .from_revision
                                                                        .map(|r| r.to_string())
                                                                        .unwrap_or_else(|| "?".into()),
                                                                    entry
                                                                        .to_revision
                                                                        .map(|r| r.to_string())
                                                                        .unwrap_or_else(|| "?".into()),
                                                                )),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.text_muted)
                                                        .child(
                                                            entry
                                                                .timestamp
                                                                .format("%H:%M:%S UTC")
                                                                .to_string(),
                                                        ),
                                                ),
                                        )
                                        .children(entry.diffs.into_iter().take(6).enumerate().map(
                                            |(di, d)| {
                                                let (sym, variant, detail) = match d.kind {
                                                    FieldDiffKind::Added => (
                                                        "+",
                                                        BadgeVariant::Success,
                                                        format!(
                                                            "{} = {}",
                                                            d.label,
                                                            d.new_value.unwrap_or_default()
                                                        ),
                                                    ),
                                                    FieldDiffKind::Modified => (
                                                        "~",
                                                        BadgeVariant::Warning,
                                                        format!(
                                                            "{}: {} → {}",
                                                            d.label,
                                                            d.old_value.unwrap_or_default(),
                                                            d.new_value.unwrap_or_default()
                                                        ),
                                                    ),
                                                    FieldDiffKind::Removed => (
                                                        "-",
                                                        BadgeVariant::Destructive,
                                                        format!(
                                                            "{} (was {})",
                                                            d.label,
                                                            d.old_value.unwrap_or_default()
                                                        ),
                                                    ),
                                                };
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .text_xs()
                                                    .child(badge(sym, variant, theme))
                                                    .child(selectable_text(
                                                        format!("hist-diff-{}-{di}", entry.id),
                                                        detail,
                                                    ))
                                            },
                                        ))
                                })),
                        )
                        .when(selected_only && !snapshots.is_empty(), |el| {
                            el.child(
                                card(theme)
                                    .child(section_header(
                                        theme,
                                        format!("Captured Local Snapshots ({})", snapshots.len()),
                                        selected_uri.clone().unwrap_or_default(),
                                    ))
                                    .children(snapshots.into_iter().take(8).map(|snap| {
                                        muted_box(theme).child(
                                            div()
                                                .flex()
                                                .justify_between()
                                                .text_xs()
                                                .child(format!(
                                                    "rv. {} · {} properties",
                                                    snap.revision
                                                        .map(|r| r.to_string())
                                                        .unwrap_or_else(|| "?".into()),
                                                    snap.rows.len()
                                                ))
                                                .child(
                                                    snap.captured_at
                                                        .format("%Y-%m-%d %H:%M:%S UTC")
                                                        .to_string(),
                                                ),
                                        )
                                    })),
                            )
                        })
                        .into_any_element()
                }
                HistoryViewMode::ServerAuditTrail => {
                    let trail = self.hub.audit_trail.clone();
                    card(theme)
                        .child(section_header(
                            theme,
                            "Server Audit Trail & Time-Travel",
                            selected_uri
                                .as_deref()
                                .unwrap_or("Select a card on the canvas to load its /audit-trail"),
                        ))
                        .when(trail.is_none(), |el| {
                            el.child(empty_state(
                                theme,
                                "No Audit Trail loaded",
                                "Click Audit on any Logistics Object card to fetch its historical revisions.",
                            ))
                        })
                        .when_some(trail, |el, t| {
                            el.children(t.action_requests.into_iter().take(12).map(|ar| {
                                let ts = ar.requested_at.clone();
                                let target_lo = selected_uri.clone();
                                muted_box(theme).child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(badge(
                                                    format!(
                                                        "rv. {}",
                                                        ar.revision
                                                            .map(|r| r.to_string())
                                                            .unwrap_or_else(|| "?".into())
                                                    ),
                                                    BadgeVariant::Secondary,
                                                    theme,
                                                ))
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .child(ar.description.unwrap_or(ar.request_type)),
                                                ),
                                        )
                                        .when_some(ts, |r_el, timestamp| {
                                            r_el.child(button(
                                                gpui::ElementId::Name(
                                                    format!("at-{timestamp}").into(),
                                                ),
                                                "Time-Travel (?at=)",
                                                ButtonVariant::Outline,
                                                theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    if let Some(ref u) = target_lo {
                                                        this.active_menu = None;
                                                        this.fetch_lo(
                                                            u.clone(),
                                                            Some(timestamp.clone()),
                                                            cx,
                                                        );
                                                    }
                                                }),
                                            ))
                                        }),
                                )
                            }))
                        })
                        .into_any_element()
                }
            })
    }

    // -----------------------------------------------------------------------
    // Tab 5: ONE Record 2.3.0 Workflows (Action Requests, Subscriptions, Delegations, Verifications)
    // -----------------------------------------------------------------------
    fn render_tab_workflows(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let active = self.workflow_tab;

        let sub_tabs = tabs_list(
            theme,
            vec![
                tab_trigger(
                    "wf-ar",
                    format!("Action Requests ({})", self.hub.action_requests.len()),
                    active == WorkflowSubTab::ActionRequests,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.workflow_tab = WorkflowSubTab::ActionRequests;
                        cx.notify();
                    }),
                ),
                tab_trigger(
                    "wf-sub",
                    "Subscriptions",
                    active == WorkflowSubTab::Subscriptions,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.workflow_tab = WorkflowSubTab::Subscriptions;
                        cx.notify();
                    }),
                ),
                tab_trigger(
                    "wf-del",
                    "Access Delegations",
                    active == WorkflowSubTab::AccessDelegations,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.workflow_tab = WorkflowSubTab::AccessDelegations;
                        cx.notify();
                    }),
                ),
                tab_trigger(
                    "wf-ver",
                    "Verifications (2.3)",
                    active == WorkflowSubTab::Verifications,
                    theme,
                    cx.listener(|this, _, _, cx| {
                        this.workflow_tab = WorkflowSubTab::Verifications;
                        cx.notify();
                    }),
                ),
            ],
        );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(sub_tabs)
            .child(match active {
                WorkflowSubTab::ActionRequests => {
                    let reqs = self.hub.action_requests.clone();
                    card(theme)
                        .child(section_header(
                            theme,
                            "Action Requests Inbox",
                            "Inspect, accept, reject, or revoke ChangeRequests, SubscriptionRequests, and more.",
                        ))
                        .child(
                            div()
                                .flex()
                                .items_end()
                                .gap_2()
                                .child(div().flex_1().child(field(
                                    theme,
                                    "ActionRequest URI",
                                    self.modal_forms.action_req_uri_input.clone(),
                                )))
                                .child(button(
                                    "inspect-ar-btn",
                                    "Inspect",
                                    ButtonVariant::Primary,
                                    theme,
                                    cx.listener(|this, _, _, cx| {
                                        let u = this
                                            .modal_forms
                                            .action_req_uri_input
                                            .read(cx)
                                            .text()
                                            .trim()
                                            .to_string();
                                        if !u.is_empty() {
                                            this.inspect_action_request(u, cx);
                                        }
                                    }),
                                )),
                        )
                        .when(reqs.is_empty(), |el| {
                            el.child(empty_state(
                                theme,
                                "No Action Requests tracked",
                                "Submit a PATCH on a card or paste an ActionRequest URI above.",
                            ))
                        })
                        .children(reqs.into_iter().take(10).map(|ar| {
                            let u1 = ar.uri.clone();
                            let u2 = ar.uri.clone();
                            let u3 = ar.uri.clone();
                            muted_box(theme).child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(badge(
                                                        ar.request_type,
                                                        BadgeVariant::Accent,
                                                        theme,
                                                    ))
                                                    .child(badge(
                                                        format!("{:?}", ar.status),
                                                        BadgeVariant::Secondary,
                                                        theme,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted)
                                                    .child(selectable_text(
                                                        format!("ar-uri-{}", ar.uri),
                                                        ar.uri.clone(),
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap_1p5()
                                            .child(button(
                                                gpui::ElementId::Name(
                                                    format!("acc-{}", ar.uri).into(),
                                                ),
                                                "Accept",
                                                ButtonVariant::Success,
                                                theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.decide_action_request(
                                                        u1.clone(),
                                                        Some(RequestStatus::RequestAccepted),
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(button(
                                                gpui::ElementId::Name(
                                                    format!("rej-{}", ar.uri).into(),
                                                ),
                                                "Reject",
                                                ButtonVariant::Destructive,
                                                theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.decide_action_request(
                                                        u2.clone(),
                                                        Some(RequestStatus::RequestRejected),
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(button(
                                                gpui::ElementId::Name(
                                                    format!("rvk-{}", ar.uri).into(),
                                                ),
                                                "Revoke",
                                                ButtonVariant::Outline,
                                                theme,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.decide_action_request(u3.clone(), None, cx);
                                                }),
                                            )),
                                    ),
                            )
                        }))
                        .into_any_element()
                }
                WorkflowSubTab::Subscriptions => card(theme)
                    .child(section_header(
                        theme,
                        "Create Pub/Sub Subscription",
                        "Register interest in a Logistics Object URI or Cargo class via POST /subscriptions.",
                    ))
                    .child(field(
                        theme,
                        "Subscriber Callback Base URI",
                        self.modal_forms.sub_subscriber_uri.clone(),
                    ))
                    .child(field(
                        theme,
                        "Topic (LO URI or cargo:Shipment)",
                        self.modal_forms.sub_topic.clone(),
                    ))
                    .child(div().flex().justify_end().child(button(
                        "submit-sub-btn",
                        "Create Subscription",
                        ButtonVariant::Primary,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.submit_subscription(cx);
                        }),
                    )))
                    .into_any_element(),
                WorkflowSubTab::AccessDelegations => card(theme)
                    .child(section_header(
                        theme,
                        "Delegate Data Access",
                        "Grant a downstream partner read/patch/event permissions via POST /access-delegations.",
                    ))
                    .child(field(
                        theme,
                        "Target Logistics Object URI",
                        self.modal_forms.del_lo_uri.clone(),
                    ))
                    .child(field(
                        theme,
                        "Partner Organization / Agent URI",
                        self.modal_forms.del_partner_uri.clone(),
                    ))
                    .child(field(
                        theme,
                        "Description",
                        self.modal_forms.del_desc.clone(),
                    ))
                    .child(div().flex().justify_end().child(button(
                        "submit-del-btn",
                        "Create Access Delegation",
                        ButtonVariant::Primary,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.submit_access_delegation(cx);
                        }),
                    )))
                    .into_any_element(),
                WorkflowSubTab::Verifications => card(theme)
                    .child(section_header(
                        theme,
                        "Submit Verification Request (API 2.3.0)",
                        "Signal verification outcomes or anomalies via POST /verification-requests.",
                    ))
                    .child(field(
                        theme,
                        "Logistics Object URI",
                        self.modal_forms.ver_lo_uri.clone(),
                    ))
                    .child(field(
                        theme,
                        "Verification Note",
                        self.modal_forms.ver_desc.clone(),
                    ))
                    .child(div().flex().justify_end().child(button(
                        "submit-ver-btn",
                        "Submit Verification",
                        ButtonVariant::Primary,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.submit_verification(cx);
                        }),
                    )))
                    .into_any_element(),
            })
    }

    // -----------------------------------------------------------------------
    // Tab 6: Multi-Ontology Selector (All Historic ONE Record Versions + Extensions)
    // -----------------------------------------------------------------------
    fn render_tab_ontologies(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(section_header(
                                theme,
                                "IATA ONE Record Standard Versions",
                                "ONE Record 2026-07 is active by default. Enable multiple versions simultaneously if needed.",
                            ))
                            .child(badge(
                                format!(
                                    "{} classes · {} properties",
                                    self.ontology.classes.len(),
                                    self.ontology.properties.len()
                                ),
                                BadgeVariant::Accent,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(OntologyVersion::ALL.into_iter().map(|ver| {
                                let enabled = self.config.enabled_ontology_versions.contains(&ver);
                                div()
                                    .id(gpui::ElementId::Name(format!("ont-{}", ver.id()).into()))
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(if enabled {
                                        theme.accent_soft
                                    } else {
                                        theme.pill_bg
                                    })
                                    .border_1()
                                    .border_color(if enabled {
                                        theme.accent_border
                                    } else {
                                        theme.card_border
                                    })
                                    .hover(|s| s.bg(theme.accent_soft))
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(if enabled {
                                        theme.accent_text
                                    } else {
                                        theme.text_secondary
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_ontology_version(ver, cx);
                                    }))
                                    .when(enabled, |el| {
                                        el.child(icon_px(Icon::Check, 12.0, theme.accent_text))
                                    })
                                    .child(ver.label().to_string())
                            })),
                    ),
            )
            .child(
                card(theme)
                    .child(section_header(
                        theme,
                        "Custom Extension Ontologies (.ttl)",
                        "Load internal organization ontologies alongside ONE Record. Classes & properties merge live.",
                    ))
                    .children(self.config.custom_ontologies.clone().into_iter().map(|ext| {
                        let ext_id = ext.id;
                        muted_box(theme).child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .child(ext.name),
                                        )
                                        .child(badge(
                                            format!("{}:", ext.namespace_prefix),
                                            BadgeVariant::Secondary,
                                            theme,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(switch_row(
                                            gpui::ElementId::Name(format!("tog-ext-{ext_id}").into()),
                                            if ext.enabled { "Active" } else { "Disabled" },
                                            ext.enabled,
                                            theme,
                                            cx.listener(move |this, _, _, cx| {
                                                this.toggle_custom_ontology(ext_id, cx);
                                            }),
                                        ))
                                        .child(button(
                                            gpui::ElementId::Name(format!("del-ext-{ext_id}").into()),
                                            "Remove",
                                            ButtonVariant::Destructive,
                                            theme,
                                            cx.listener(move |this, _, _, cx| {
                                                this.delete_custom_ontology(ext_id, cx);
                                            }),
                                        )),
                                ),
                        )
                    }))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().flex_1().child(field(
                                theme,
                                "Extension Name",
                                self.server_form.custom_ont_name.clone(),
                            )))
                            .child(div().w(px(140.0)).child(field(
                                theme,
                                "Prefix",
                                self.server_form.custom_ont_prefix.clone(),
                            ))),
                    )
                    .child(field(
                        theme,
                        "Turtle (.ttl) Content",
                        self.server_form.custom_ont_ttl.clone(),
                    ))
                    .child(div().flex().justify_end().child(button(
                        "add-custom-ont-btn",
                        "Add Extension Ontology",
                        ButtonVariant::Primary,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.add_custom_ontology(cx);
                        }),
                    ))),
            )
    }

    // -----------------------------------------------------------------------
    // Tab 7: Workspace (Network Save/Restore & Proxy URL)
    // -----------------------------------------------------------------------
    fn render_tab_workspace(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(theme)
                    .child(section_header(
                        theme,
                        "Proxy Routing",
                        "Requests route via the local CORS/auth proxy by default.",
                    ))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap_3()
                            .child(div().flex_1().child(field(
                                theme,
                                "Default Proxy Base URL",
                                self.server_form.proxy_url_input.clone(),
                            )))
                            .child(button(
                                "save-proxy-url-btn",
                                "Apply Proxy URL",
                                ButtonVariant::Outline,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    let txt = this
                                        .server_form
                                        .proxy_url_input
                                        .read(cx)
                                        .text()
                                        .trim()
                                        .to_string();
                                    this.config.proxy_url =
                                        if txt.is_empty() { None } else { Some(txt) };
                                    this.client
                                        .token_manager()
                                        .set_proxy_url(this.config.proxy_url.clone());
                                    this.persist_config();
                                    this.show_toast("Proxy URL updated", false, cx);
                                }),
                            )),
                    ),
            )
            .child(
                card(theme)
                    .child(section_header(
                        theme,
                        "Save / Restore Canvas Network",
                        "Export or import canvas layouts (compatible with legacy nf-*.json files).",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button(
                                "export-network-btn",
                                "Copy Network JSON to Clipboard",
                                ButtonVariant::Secondary,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    let doc = export_canvas_document(
                                        &this.nodes,
                                        &this.edges,
                                        this.viewport,
                                    );
                                    if let Ok(json) = serde_json::to_string_pretty(&doc) {
                                        cx.write_to_clipboard(ClipboardItem::new_string(json));
                                        this.show_toast(
                                            "Network JSON copied to clipboard",
                                            false,
                                            cx,
                                        );
                                    }
                                }),
                            ))
                            .child(button(
                                "clear-canvas-btn",
                                "Clear Canvas",
                                ButtonVariant::Destructive,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    this.clear_canvas(cx);
                                }),
                            )),
                    )
                    .child(field(
                        theme,
                        "Paste Network JSON to Restore",
                        self.modal_forms.network_json_input.clone(),
                    ))
                    .child(div().flex().justify_end().child(button(
                        "restore-network-btn",
                        "Restore Network",
                        ButtonVariant::Primary,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            let raw = this
                                .modal_forms
                                .network_json_input
                                .read(cx)
                                .text()
                                .to_string();
                            match serde_json::from_str::<CanvasDocument>(&raw) {
                                Ok(doc) => {
                                    this.active_menu = None;
                                    this.load_canvas_document(doc, cx);
                                    this.show_toast("Network restored!", false, cx);
                                }
                                Err(e) => {
                                    this.show_toast(format!("Invalid JSON: {e}"), true, cx);
                                }
                            }
                        }),
                    ))),
            )
    }

    // -----------------------------------------------------------------------
    // Tab 8: UI Settings (Notifications & Appearance)
    // -----------------------------------------------------------------------
    fn render_tab_ui_settings(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let current_secs = self.config.notification_timeout_secs.max(1);
        const PRESET_TIMEOUTS: &[u64] = &[3, 5, 10, 15, 30];
        let current_depth = self.config.search_linked_depth.clamp(
            crate::state::MIN_SEARCH_LINKED_DEPTH,
            crate::state::MAX_SEARCH_LINKED_DEPTH,
        );
        const PRESET_SEARCH_DEPTHS: &[u32] = &[1, 2, 3, 5, 8];

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                card(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(section_header(
                                theme,
                                "Full-Text Search",
                                "Searches all loaded canvas objects by default. Optionally traverse linked Logistics Objects up to a configurable hop depth.",
                            ))
                            .child(badge(
                                format!(
                                    "Depth: {current_depth} {}",
                                    if current_depth == 1 { "level" } else { "levels" }
                                ),
                                BadgeVariant::Accent,
                                theme,
                            )),
                    )
                    .child(switch_row(
                        "ui-search-linked-objects",
                        "Search linked objects beyond canvas",
                        self.config.search_linked_objects,
                        theme,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_search_linked_objects(cx);
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap_3()
                            .child(div().w(px(220.0)).child(field(
                                theme,
                                "Linked object traversal depth (levels)",
                                self.modal_forms.search_linked_depth_input.clone(),
                            )))
                            .child(button(
                                "save-search-depth-btn",
                                "Apply",
                                ButtonVariant::Outline,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    let raw = this
                                        .modal_forms
                                        .search_linked_depth_input
                                        .read(cx)
                                        .text()
                                        .to_string();
                                    this.apply_search_linked_depth(&raw, true, cx);
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme.text_secondary)
                                    .child("Presets:"),
                            )
                            .children(PRESET_SEARCH_DEPTHS.iter().copied().map(|depth| {
                                let label =
                                    if depth == neoneplay_storage::DEFAULT_SEARCH_LINKED_DEPTH {
                                        format!("{depth} (Default)")
                                    } else {
                                        format!(
                                            "{depth} {}",
                                            if depth == 1 { "level" } else { "levels" }
                                        )
                                    };
                                button(
                                    gpui::ElementId::Name(
                                        format!("search-depth-preset-{depth}").into(),
                                    ),
                                    label,
                                    ButtonVariant::Chip {
                                        active: current_depth == depth,
                                    },
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_search_linked_depth(depth, true, cx);
                                    }),
                                )
                            })),
                    ),
            )
            .child(
                card(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(section_header(
                                theme,
                                "Notifications",
                                "Notifications appear at the top right below the header and stay open while hovered.",
                            ))
                            .child(badge(
                                format!("Current: {current_secs}s"),
                                BadgeVariant::Accent,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap_3()
                            .child(div().w(px(220.0)).child(field(
                                theme,
                                "Auto-dismiss delay (seconds)",
                                self.modal_forms.notification_timeout_input.clone(),
                            )))
                            .child(button(
                                "save-notif-timeout-btn",
                                "Apply",
                                ButtonVariant::Primary,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    let raw = this
                                        .modal_forms
                                        .notification_timeout_input
                                        .read(cx)
                                        .text()
                                        .to_string();
                                    this.apply_notification_timeout(&raw, true, cx);
                                }),
                            ))
                            .child(button(
                                "test-notif-btn",
                                "Test Notification",
                                ButtonVariant::Outline,
                                theme,
                                cx.listener(|this, _, _, cx| {
                                    let secs = this.config.notification_timeout_secs.max(1);
                                    this.show_toast(
                                        format!(
                                            "Sample notification — auto-dismisses after {secs}s (hover to pause)"
                                        ),
                                        false,
                                        cx,
                                    );
                                }),
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(theme.text_secondary)
                                    .child("Presets:"),
                            )
                            .children(PRESET_TIMEOUTS.iter().copied().map(|secs| {
                                let label = if secs == neoneplay_storage::DEFAULT_NOTIFICATION_TIMEOUT_SECS {
                                    format!("{secs}s (Default)")
                                } else {
                                    format!("{secs}s")
                                };
                                button(
                                    gpui::ElementId::Name(format!("notif-preset-{secs}").into()),
                                    label,
                                    ButtonVariant::Chip {
                                        active: current_secs == secs,
                                    },
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_notification_timeout(secs, true, cx);
                                    }),
                                )
                            })),
                    ),
            )
            .child(
                card(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(section_header(
                                theme,
                                "Appearance",
                                "Follow your OS / browser theme automatically, or pin Light or Dark mode.",
                            ))
                            .child(badge(
                                match self.config.theme_mode {
                                    neoneplay_storage::ThemeMode::System => {
                                        if self.system_dark_mode {
                                            "System · Dark".to_string()
                                        } else {
                                            "System · Light".to_string()
                                        }
                                    }
                                    neoneplay_storage::ThemeMode::Light => "Light".to_string(),
                                    neoneplay_storage::ThemeMode::Dark => "Dark".to_string(),
                                },
                                BadgeVariant::Accent,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children([
                                (neoneplay_storage::ThemeMode::System, "System (Default)"),
                                (neoneplay_storage::ThemeMode::Light, "Light"),
                                (neoneplay_storage::ThemeMode::Dark, "Dark"),
                            ]
                            .into_iter()
                            .map(|(mode, label)| {
                                let active = self.config.theme_mode == mode;
                                button(
                                    gpui::ElementId::Name(format!("theme-mode-{mode:?}").into()),
                                    label,
                                    ButtonVariant::Chip { active },
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_theme_mode(mode, cx);
                                    }),
                                )
                            })),
                    ),
            )
            .child(
                card(theme)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(section_header(
                                theme,
                                "Canvas Drag Behavior",
                                "Choose what left-dragging on empty canvas does. Right/middle-drag always pans, and dragging any selected card moves all selected cards together.",
                            ))
                            .child(badge(
                                match self.config.canvas_drag_mode {
                                    neoneplay_storage::CanvasDragMode::PanDefaultShiftSelect => {
                                        "Pan · Shift+Drag Select".to_string()
                                    }
                                    neoneplay_storage::CanvasDragMode::SelectDefault => {
                                        "Drag Select".to_string()
                                    }
                                },
                                BadgeVariant::Accent,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .children([
                                (
                                    neoneplay_storage::CanvasDragMode::PanDefaultShiftSelect,
                                    "Pan on drag · Shift+drag to select (Default)",
                                ),
                                (
                                    neoneplay_storage::CanvasDragMode::SelectDefault,
                                    "Select multiple cards on drag",
                                ),
                            ]
                            .into_iter()
                            .map(|(mode, label)| {
                                let active = self.config.canvas_drag_mode == mode;
                                button(
                                    gpui::ElementId::Name(
                                        format!("canvas-drag-mode-{mode:?}").into(),
                                    ),
                                    label,
                                    ButtonVariant::Chip { active },
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_canvas_drag_mode(mode, cx);
                                    }),
                                )
                            })),
                    ),
            )
    }
}
