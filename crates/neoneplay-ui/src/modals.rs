use gpui::{
    ClipboardItem, Context, InteractiveElement, ParentElement, Styled, Window, div, prelude::*, px,
    rgb, rgba,
};
use neoneplay_auth::AuthMethod;
use neoneplay_core::{CanvasDocument, FieldDiffKind, RequestStatus};
use neoneplay_ontology::OntologyVersion;

use crate::state::{ActiveModal, HubTab, export_canvas_document};
use crate::theme::parse_hex_color;
use crate::{NeonePlayApp, ServerAuthKind};

const PRESET_COLORS: &[&str] = &[
    "#DD7373", "#EAD94C", "#51A3A3", "#8B5CF6", "#3B82F6", "#10B981", "#F97316", "#EC4899",
];

impl NeonePlayApp {
    pub fn render_active_modal(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let content = match &self.active_modal {
            ActiveModal::None => div().into_any_element(),
            ActiveModal::ServerManager => self.render_server_manager_modal(window, cx).into_any_element(),
            ActiveModal::CreateLo => self.render_create_lo_modal(window, cx).into_any_element(),
            ActiveModal::Events { lo_uri } => self
                .render_events_modal(vec![lo_uri.clone()], false, window, cx)
                .into_any_element(),
            ActiveModal::BulkEvents => {
                let uris: Vec<String> = self.hub.selected_nodes.iter().cloned().collect();
                self.render_events_modal(uris, true, window, cx)
                    .into_any_element()
            }
            ActiveModal::History { selected_only } => self
                .render_history_modal(*selected_only, window, cx)
                .into_any_element(),
            ActiveModal::OneRecordHub { tab } => {
                self.render_hub_modal(*tab, window, cx).into_any_element()
            }
            ActiveModal::NetworkIo => self.render_network_io_modal(window, cx).into_any_element(),
        };

        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x0f172a66))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(860.0))
                    .max_h(px(720.0))
                    .p_5()
                    .rounded_3xl()
                    .bg(theme.modal_bg)
                    .border_1()
                    .border_color(theme.card_border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .overflow_hidden()
                    // Top close button row (1-to-1 with Settings.js / EventPanel.js)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(match &self.active_modal {
                                        ActiveModal::ServerManager => "ONE Record Server Manager",
                                        ActiveModal::CreateLo => "Create Logistics Object (Cargo 3.3.0)",
                                        ActiveModal::Events { .. } => "Logistics Events (Cargo 3.3.0)",
                                        ActiveModal::BulkEvents => "Bulk Logistics Events (API 2.3.0)",
                                        ActiveModal::History { .. } => "Live Change History & Snapshots",
                                        ActiveModal::OneRecordHub { .. } => "ONE Record 2026-07 Hub",
                                        ActiveModal::NetworkIo => "Save / Restore Network",
                                        ActiveModal::None => "",
                                    }),
                            )
                            .child(
                                div()
                                    .id("modal-close-btn")
                                    .cursor_pointer()
                                    .size(px(34.0))
                                    .rounded_full()
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .text_color(rgb(0xffffff))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_modal = ActiveModal::None;
                                        cx.notify();
                                    }))
                                    .child("×"),
                            ),
                    )
                    .child(div().flex_1().overflow_hidden().child(content)),
            )
    }

    fn render_server_manager_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let servers = self.config.servers.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Proxy configuration bar (route via proxy by default!)
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Default CORS Proxy URL:"),
                    )
                    .child(div().flex_1().child(self.server_form.proxy_url_input.clone())),
            )
            // Saved Servers Table
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!("Saved Connections ({})", servers.len())),
                    )
                    .when(servers.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child("No servers configured yet. Add a NE:ONE server below."),
                        )
                    })
                    .children(servers.into_iter().map(|srv| {
                        let sid = srv.id;
                        let is_oidc = matches!(srv.auth_method, AuthMethod::OidcPkce { .. });
                        let creds = self.client.token_manager().get_credentials(sid);
                        let tok_status = match &srv.auth_method {
                            AuthMethod::None => "Open".to_string(),
                            AuthMethod::StaticBearer => {
                                if creds.static_token.is_some() {
                                    "Static Bearer".to_string()
                                } else {
                                    "No Token".to_string()
                                }
                            }
                            AuthMethod::OAuth2ClientCredentials { .. } => {
                                if creds.token_state.is_valid() {
                                    "ClientCreds (Active)".to_string()
                                } else {
                                    "ClientCreds (Auto)".to_string()
                                }
                            }
                            AuthMethod::OidcPkce { .. } => {
                                if creds.token_state.is_valid() {
                                    "SSO Active (Auto-Renew)".to_string()
                                } else {
                                    "SSO Sign-in Needed".to_string()
                                }
                            }
                            AuthMethod::TokenExchange { .. } => "Token Exchange".to_string(),
                            AuthMethod::SharedProfile { .. } => "Shared Profile".to_string(),
                        };

                        div()
                            .p_2()
                            .rounded_xl()
                            .bg(theme.card_bg)
                            .border_1()
                            .border_color(theme.card_border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .size(px(14.0))
                                            .rounded_full()
                                            .bg(parse_hex_color(&srv.color)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .child(srv.org_name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted)
                                                    .child(format!(
                                                        "{} · {} · {}",
                                                        srv.base_url,
                                                        tok_status,
                                                        if srv.use_proxy { "Proxy" } else { "Direct" }
                                                    )),
                                            )
                                            // Per-server advertised ontologies from GET / ServerInformation
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_wrap()
                                                    .gap_1()
                                                    .pt_0p5()
                                                    .children({
                                                        let onts = srv
                                                            .server_info
                                                            .as_ref()
                                                            .map(|i| i.supported_ontologies.clone())
                                                            .unwrap_or_default();
                                                        if onts.is_empty() {
                                                            vec![
                                                                div()
                                                                    .px_1p5()
                                                                    .py_0p5()
                                                                    .rounded_md()
                                                                    .bg(theme.pill_bg)
                                                                    .text_xs()
                                                                    .text_color(theme.text_muted)
                                                                    .child("Ontologies: click Discover")
                                                            ]
                                                        } else {
                                                            onts.into_iter()
                                                                .map(|o| {
                                                                    let short = o
                                                                        .trim_start_matches("https://onerecord.iata.org/ns/")
                                                                        .to_string();
                                                                    div()
                                                                        .px_1p5()
                                                                        .py_0p5()
                                                                        .rounded_md()
                                                                        .bg(theme.pill_bg)
                                                                        .text_xs()
                                                                        .text_color(theme.accent_hover)
                                                                        .child(short)
                                                                })
                                                                .collect()
                                                        }
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(is_oidc, |el| {
                                        el.child(
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("sso-{sid}").into(),
                                                ))
                                                .cursor_pointer()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_full()
                                                .bg(theme.accent_hover)
                                                .text_color(rgb(0xffffff))
                                                .text_xs()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.trigger_sso_login(sid, cx);
                                                }))
                                                .child("SSO Login"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(format!("disc-{sid}").into()))
                                            .cursor_pointer()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_full()
                                            .bg(theme.accent)
                                            .text_color(rgb(0xffffff))
                                            .text_xs()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.discover_server(sid, cx);
                                            }))
                                            .child("Discover"),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(format!("rm-srv-{sid}").into()))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_1()
                                            .rounded_full()
                                            .bg(theme.danger)
                                            .text_color(rgb(0xffffff))
                                            .text_xs()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.delete_server(sid, cx);
                                            }))
                                            .child("Delete"),
                                    ),
                            )
                    })),
            )
            // Add / Edit Server Form
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Add ONE Record Server"),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(self.server_form.org_name.clone()))
                            .child(div().flex_1().child(self.server_form.base_url.clone())),
                    )
                    // Color Swatches + Proxy & Auto-Accept toggles
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(div().text_xs().child("Color:"))
                                    .children(PRESET_COLORS.iter().map(|hex| {
                                        let hex_str = (*hex).to_string();
                                        let active = self.server_form.color == *hex;
                                        div()
                                            .id(gpui::ElementId::Name(format!("col-{hex}").into()))
                                            .cursor_pointer()
                                            .size(px(20.0))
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
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("toggle-use-proxy")
                                            .cursor_pointer()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_full()
                                            .bg(if self.server_form.use_proxy {
                                                theme.accent
                                            } else {
                                                theme.pill_bg
                                            })
                                            .text_color(if self.server_form.use_proxy {
                                                rgb(0xffffff)
                                            } else {
                                                theme.text_primary
                                            })
                                            .text_xs()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.server_form.use_proxy =
                                                    !this.server_form.use_proxy;
                                                cx.notify();
                                            }))
                                            .child(if self.server_form.use_proxy {
                                                "✓ Via Proxy"
                                            } else {
                                                "Direct"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("toggle-auto-accept")
                                            .cursor_pointer()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_full()
                                            .bg(if self.server_form.auto_accept {
                                                theme.accent
                                            } else {
                                                theme.pill_bg
                                            })
                                            .text_color(if self.server_form.auto_accept {
                                                rgb(0xffffff)
                                            } else {
                                                theme.text_primary
                                            })
                                            .text_xs()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.server_form.auto_accept =
                                                    !this.server_form.auto_accept;
                                                cx.notify();
                                            }))
                                            .child(if self.server_form.auto_accept {
                                                "✓ Auto-Accept PATCH"
                                            } else {
                                                "Manual PATCH Approval"
                                            }),
                                    ),
                            ),
                    )
                    // Auth Mode Selector Pills
                    .child(
                        div()
                            .flex()
                            .gap_1p5()
                            .children(
                                [
                                    ServerAuthKind::None,
                                    ServerAuthKind::StaticBearer,
                                    ServerAuthKind::ClientCredentials,
                                    ServerAuthKind::OidcPkceSso,
                                ]
                                .into_iter()
                                .map(|kind| {
                                    let active = self.server_form.auth_kind == kind;
                                    div()
                                        .id(gpui::ElementId::Name(
                                            format!("auth-{:?}", kind).into(),
                                        ))
                                        .cursor_pointer()
                                        .px_3()
                                        .py_1()
                                        .rounded_full()
                                        .bg(if active {
                                            theme.accent_hover
                                        } else {
                                            theme.pill_bg
                                        })
                                        .text_color(if active {
                                            rgb(0xffffff)
                                        } else {
                                            theme.text_primary
                                        })
                                        .text_xs()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.server_form.auth_kind = kind;
                                            cx.notify();
                                        }))
                                        .child(kind.label())
                                }),
                            ),
                    )
                    // Conditional Auth Fields
                    .when(self.server_form.auth_kind == ServerAuthKind::StaticBearer, |el| {
                        el.child(self.server_form.static_token.clone())
                    })
                    .when(
                        self.server_form.auth_kind == ServerAuthKind::ClientCredentials,
                        |el| {
                            el.child(self.server_form.token_url.clone())
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(div().flex_1().child(self.server_form.client_id.clone()))
                                        .child(div().flex_1().child(self.server_form.client_secret.clone())),
                                )
                                .child(self.server_form.scopes.clone())
                        },
                    )
                    .when(self.server_form.auth_kind == ServerAuthKind::OidcPkceSso, |el| {
                        el.child(self.server_form.issuer_url.clone())
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().flex_1().child(self.server_form.client_id.clone()))
                                    .child(div().flex_1().child(self.server_form.idp_hint.clone())),
                            )
                            .child(self.server_form.scopes.clone())
                    })
                    // Save Button
                    .child(
                        div()
                            .id("save-server-btn")
                            .cursor_pointer()
                            .w_full()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .text_color(rgb(0xffffff))
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_server_from_form(cx);
                            }))
                            .child("+ Save Server Connection"),
                    ),
            )
            // Multi-Ontology Selection (Built-in ONE Record Historic Versions + Custom Extensions)
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Active Ontologies (Multi-Select & Extensions)"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(format!(
                                        "{} classes · {} props",
                                        self.ontology.classes.len(),
                                        self.ontology.properties.len()
                                    )),
                            ),
                    )
                    // Built-in ONE Record versions (2026-07 default + all historic versions)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(OntologyVersion::ALL.into_iter().map(|ver| {
                                let enabled = self.config.enabled_ontology_versions.contains(&ver);
                                div()
                                    .id(gpui::ElementId::Name(format!("ont-{}", ver.id()).into()))
                                    .cursor_pointer()
                                    .px_2p5()
                                    .py_1()
                                    .rounded_full()
                                    .bg(if enabled {
                                        theme.accent_hover
                                    } else {
                                        theme.card_bg
                                    })
                                    .text_color(if enabled {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_primary
                                    })
                                    .text_xs()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_ontology_version(ver, cx);
                                    }))
                                    .child(if enabled {
                                        format!("✓ {}", ver.label())
                                    } else {
                                        ver.label().to_string()
                                    })
                            })),
                    )
                    // Custom internal extension ontologies list
                    .children(self.config.custom_ontologies.clone().into_iter().map(|ext| {
                        let ext_id = ext.id;
                        div()
                            .p_1p5()
                            .rounded_xl()
                            .bg(theme.card_bg)
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(format!("{} ({}:)", ext.name, ext.namespace_prefix))
                            .child(
                                div()
                                    .flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(format!("tog-ext-{ext_id}").into()))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(if ext.enabled {
                                                theme.success
                                            } else {
                                                theme.pill_bg
                                            })
                                            .text_color(if ext.enabled {
                                                rgb(0xffffff)
                                            } else {
                                                theme.text_primary
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_custom_ontology(ext_id, cx);
                                            }))
                                            .child(if ext.enabled { "Enabled" } else { "Disabled" }),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(format!("del-ext-{ext_id}").into()))
                                            .cursor_pointer()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(theme.danger)
                                            .text_color(rgb(0xffffff))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.delete_custom_ontology(ext_id, cx);
                                            }))
                                            .child("×"),
                                    ),
                            )
                    }))
                    // Add custom .ttl extension ontology
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(self.server_form.custom_ont_name.clone()))
                            .child(div().w(px(120.0)).child(self.server_form.custom_ont_prefix.clone())),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(self.server_form.custom_ont_ttl.clone()))
                            .child(
                                div()
                                    .id("add-custom-ont-btn")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.accent)
                                    .hover(|s| s.bg(theme.accent_hover))
                                    .text_color(rgb(0xffffff))
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.add_custom_ontology(cx);
                                    }))
                                    .child("+ Add .ttl"),
                            ),
                    ),
            )
    }

    fn render_create_lo_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let reg = &self.ontology;
        let filter = self.modal_forms.create_lo_filter.read(cx).text().to_lowercase();
        let classes: Vec<_> = reg
            .logistics_object_classes()
            .into_iter()
            .filter(|c| filter.is_empty() || c.local_name.to_lowercase().contains(&filter))
            .take(24)
            .collect();
        let servers = self.config.servers.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.modal_forms.create_lo_filter.clone())
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(classes.into_iter().map(|c| {
                        let name = c.local_name.clone();
                        let active = self.modal_forms.create_lo_class == name;
                        div()
                            .id(gpui::ElementId::Name(format!("cls-{name}").into()))
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(if active {
                                theme.accent_hover
                            } else {
                                theme.card_bg
                            })
                            .text_color(if active {
                                rgb(0xffffff)
                            } else {
                                theme.text_primary
                            })
                            .text_xs()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.modal_forms.create_lo_class = name.clone();
                                cx.notify();
                            }))
                            .child(c.local_name.clone())
                    })),
            )
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_xs().font_weight(gpui::FontWeight::BOLD).child("Target Server"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children(servers.into_iter().map(|s| {
                                let sid = s.id;
                                let active = self.modal_forms.create_lo_server_id == Some(sid);
                                div()
                                    .id(gpui::ElementId::Name(format!("csrv-{sid}").into()))
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(if active {
                                        theme.accent_hover
                                    } else {
                                        theme.card_bg
                                    })
                                    .text_color(if active {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_primary
                                    })
                                    .text_xs()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.modal_forms.create_lo_server_id = Some(sid);
                                        cx.notify();
                                    }))
                                    .child(s.org_name)
                            })),
                    ),
            )
            .child(
                div()
                    .id("submit-create-lo")
                    .cursor_pointer()
                    .w_full()
                    .py_2()
                    .rounded_full()
                    .bg(theme.accent)
                    .hover(|s| s.bg(theme.accent_hover))
                    .text_color(rgb(0xffffff))
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.submit_create_lo(cx);
                    }))
                    .child(format!("Create cargo:{}", self.modal_forms.create_lo_class)),
            )
    }

    fn render_events_modal(
        &self,
        target_uris: Vec<String>,
        is_bulk: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let events = self.hub.events.clone();

        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(!is_bulk, |el| {
                el.child(
                    div()
                        .p_3()
                        .rounded_2xl()
                        .bg(theme.modal_section_bg)
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(format!("Recorded Events ({})", events.len())),
                        )
                        .when(events.is_empty(), |e| {
                            e.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child("No events recorded for this Logistics Object yet."),
                            )
                        })
                        .children(events.into_iter().take(12).map(|ev| {
                            div()
                                .p_2()
                                .rounded_xl()
                                .bg(theme.card_bg)
                                .flex()
                                .justify_between()
                                .text_xs()
                                .child(format!(
                                    "[{}] {} ({})",
                                    ev.event_type,
                                    ev.event_name.unwrap_or_default(),
                                    ev.event_code.unwrap_or_default()
                                ))
                                .child(ev.event_date.unwrap_or_default())
                        })),
                )
            })
            // Create Event / StatusUpdateEvent Form
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(if is_bulk {
                                        format!("Create Bulk Event for {} LOs (API 2.3.0)", target_uris.len())
                                    } else {
                                        "Create New Logistics Event".to_string()
                                    }),
                            )
                            .child(
                                div()
                                    .id("toggle-sue")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(if self.modal_forms.event_is_status_update {
                                        theme.accent_hover
                                    } else {
                                        theme.pill_bg
                                    })
                                    .text_color(if self.modal_forms.event_is_status_update {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_primary
                                    })
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.modal_forms.event_is_status_update =
                                            !this.modal_forms.event_is_status_update;
                                        cx.notify();
                                    }))
                                    .child(if self.modal_forms.event_is_status_update {
                                        "cargo:StatusUpdateEvent (3.3.0)"
                                    } else {
                                        "cargo:LogisticsEvent"
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(div().flex_1().child(self.modal_forms.event_name.clone()))
                            .child(div().flex_1().child(self.modal_forms.event_code.clone())),
                    )
                    .child(self.modal_forms.event_org_uri.clone())
                    .when(self.modal_forms.event_is_status_update, |el| {
                        el.child(
                            div()
                                .flex()
                                .gap_2()
                                .child(div().flex_1().child(self.modal_forms.event_piece_count.clone()))
                                .child(div().flex_1().child(self.modal_forms.event_tm_ref.clone())),
                        )
                    })
                    .child(
                        div()
                            .id("submit-event-btn")
                            .cursor_pointer()
                            .w_full()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .hover(|s| s.bg(theme.accent_hover))
                            .text_color(rgb(0xffffff))
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.submit_logistics_event(target_uris.clone(), cx);
                            }))
                            .child(if is_bulk { "Send Bulk Event" } else { "Add Event" }),
                    ),
            )
    }

    fn render_hub_modal(
        &self,
        active_tab: HubTab,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let tabs = [
            (HubTab::ActionRequests, "Action Requests"),
            (HubTab::AuditTrail, "Audit Trail"),
            (HubTab::Subscriptions, "Subscriptions"),
            (HubTab::AccessDelegations, "Access Delegations"),
            (HubTab::Verifications, "Verifications (2.3)"),
        ];

        div()
            .flex()
            .flex_col()
            .gap_3()
            // Tab Bar
            .child(
                div()
                    .flex()
                    .gap_1p5()
                    .children(tabs.into_iter().map(|(tab, label)| {
                        let active = tab == active_tab;
                        div()
                            .id(gpui::ElementId::Name(format!("hub-{:?}", tab).into()))
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(if active {
                                theme.accent_hover
                            } else {
                                theme.modal_section_bg
                            })
                            .text_color(if active {
                                rgb(0xffffff)
                            } else {
                                theme.text_primary
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_modal = ActiveModal::OneRecordHub { tab };
                                cx.notify();
                            }))
                            .child(label)
                    })),
            )
            // Tab Body
            .child(match active_tab {
                HubTab::ActionRequests => {
                    let reqs = self.hub.action_requests.clone();
                    div()
                        .p_3()
                        .rounded_2xl()
                        .bg(theme.modal_section_bg)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(div().flex_1().child(self.modal_forms.action_req_uri_input.clone()))
                                .child(
                                    div()
                                        .id("inspect-ar-btn")
                                        .cursor_pointer()
                                        .px_4()
                                        .py_1p5()
                                        .rounded_full()
                                        .bg(theme.accent)
                                        .text_color(rgb(0xffffff))
                                        .text_xs()
                                        .on_click(cx.listener(|this, _, _, cx| {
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
                                        }))
                                        .child("Inspect"),
                                ),
                        )
                        .children(reqs.into_iter().take(10).map(|ar| {
                            let u1 = ar.uri.clone();
                            let u2 = ar.uri.clone();
                            let u3 = ar.uri.clone();
                            div()
                                .p_2()
                                .rounded_xl()
                                .bg(theme.card_bg)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .text_xs()
                                        .child(format!(
                                            "{} · {:?}",
                                            ar.request_type, ar.status
                                        ))
                                        .child(ar.uri.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(
                                            div()
                                                .id(gpui::ElementId::Name(format!("acc-{}", ar.uri).into()))
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_full()
                                                .bg(theme.success)
                                                .text_color(rgb(0xffffff))
                                                .text_xs()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.decide_action_request(
                                                        u1.clone(),
                                                        Some(RequestStatus::RequestAccepted),
                                                        cx,
                                                    );
                                                }))
                                                .child("Accept"),
                                        )
                                        .child(
                                            div()
                                                .id(gpui::ElementId::Name(format!("rej-{}", ar.uri).into()))
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_full()
                                                .bg(theme.danger)
                                                .text_color(rgb(0xffffff))
                                                .text_xs()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.decide_action_request(
                                                        u2.clone(),
                                                        Some(RequestStatus::RequestRejected),
                                                        cx,
                                                    );
                                                }))
                                                .child("Reject"),
                                        )
                                        .child(
                                            div()
                                                .id(gpui::ElementId::Name(format!("rvk-{}", ar.uri).into()))
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_full()
                                                .bg(theme.warning)
                                                .text_color(rgb(0xffffff))
                                                .text_xs()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.decide_action_request(u3.clone(), None, cx);
                                                }))
                                                .child("Revoke"),
                                        ),
                                )
                        }))
                        .into_any_element()
                }
                HubTab::AuditTrail => {
                    let trail = self.hub.audit_trail.clone();
                    let lo_uri = self.hub.selected_lo_uri.clone();
                    div()
                        .p_3()
                        .rounded_2xl()
                        .bg(theme.modal_section_bg)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(format!(
                                    "Audit Trail for: {}",
                                    lo_uri.as_deref().unwrap_or("(click Audit Trail on any card)")
                                )),
                        )
                        .when_some(trail, |el, t| {
                            el.children(t.action_requests.into_iter().take(12).map(|ar| {
                                let ts = ar.requested_at.clone();
                                let target_lo = lo_uri.clone();
                                div()
                                    .p_2()
                                    .rounded_xl()
                                    .bg(theme.card_bg)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_xs()
                                    .child(format!(
                                        "rv. {} · {} · {:?}",
                                        ar.revision.map(|r| r.to_string()).unwrap_or_else(|| "?".into()),
                                        ar.description.unwrap_or(ar.request_type),
                                        ar.status
                                    ))
                                    .when_some(ts, |r_el, timestamp| {
                                        r_el.child(
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("at-{timestamp}").into(),
                                                ))
                                                .cursor_pointer()
                                                .px_2()
                                                .py_1()
                                                .rounded_full()
                                                .bg(theme.accent)
                                                .text_color(rgb(0xffffff))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(ref u) = target_lo {
                                                        this.active_modal = ActiveModal::None;
                                                        this.fetch_lo(
                                                            u.clone(),
                                                            Some(timestamp.clone()),
                                                            cx,
                                                        );
                                                    }
                                                }))
                                                .child("Time-Travel (?at=)"),
                                        )
                                    })
                            }))
                        })
                        .into_any_element()
                }
                HubTab::Subscriptions => div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.modal_forms.sub_subscriber_uri.clone())
                    .child(self.modal_forms.sub_topic.clone())
                    .child(
                        div()
                            .id("submit-sub-btn")
                            .cursor_pointer()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .text_color(rgb(0xffffff))
                            .text_xs()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_subscription(cx);
                            }))
                            .child("POST /subscriptions"),
                    )
                    .into_any_element(),
                HubTab::AccessDelegations => div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.modal_forms.del_lo_uri.clone())
                    .child(self.modal_forms.del_partner_uri.clone())
                    .child(self.modal_forms.del_desc.clone())
                    .child(
                        div()
                            .id("submit-del-btn")
                            .cursor_pointer()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .text_color(rgb(0xffffff))
                            .text_xs()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_access_delegation(cx);
                            }))
                            .child("POST /access-delegations"),
                    )
                    .into_any_element(),
                HubTab::Verifications => div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(self.modal_forms.ver_lo_uri.clone())
                    .child(self.modal_forms.ver_desc.clone())
                    .child(
                        div()
                            .id("submit-ver-btn")
                            .cursor_pointer()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .text_color(rgb(0xffffff))
                            .text_xs()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit_verification(cx);
                            }))
                            .child("POST /verification-requests"),
                    )
                    .into_any_element(),
            })
    }

    fn render_history_modal(
        &self,
        selected_only: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        let selected_uri = self.hub.selected_lo_uri.clone();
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
            .gap_3()
            // Filter Tabs + Live Watch toggle
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("hist-tab-all")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(if !selected_only {
                                        theme.accent_hover
                                    } else {
                                        theme.modal_section_bg
                                    })
                                    .text_color(if !selected_only {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_primary
                                    })
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_modal = ActiveModal::History {
                                            selected_only: false,
                                        };
                                        cx.notify();
                                    }))
                                    .child(format!(
                                        "All Open Data ({})",
                                        self.hub.history_feed.len()
                                    )),
                            )
                            .child(
                                div()
                                    .id("hist-tab-sel")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1()
                                    .rounded_full()
                                    .bg(if selected_only {
                                        theme.accent_hover
                                    } else {
                                        theme.modal_section_bg
                                    })
                                    .text_color(if selected_only {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_primary
                                    })
                                    .text_xs()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.active_modal = ActiveModal::History {
                                            selected_only: true,
                                        };
                                        cx.notify();
                                    }))
                                    .child("Selected Item"),
                            ),
                    )
                    .child(
                        div()
                            .id("hist-toggle-watch")
                            .cursor_pointer()
                            .px_3()
                            .py_1()
                            .rounded_full()
                            .bg(if self.hub.live_watch_enabled {
                                theme.success
                            } else {
                                theme.pill_bg
                            })
                            .text_color(if self.hub.live_watch_enabled {
                                rgb(0xffffff)
                            } else {
                                theme.text_primary
                            })
                            .text_xs()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_live_watch(cx);
                            }))
                            .child(if self.hub.live_watch_enabled {
                                "● Live Watch Active"
                            } else {
                                "Enable Live Watch"
                            }),
                    ),
            )
            // Live Change Feed with exact field-by-field diffs
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(format!("Detected Changes ({})", entries.len())),
                    )
                    .when(entries.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child("No live changes detected yet. Enable Live Watch or reload any open Logistics Object to capture field diffs automatically."),
                        )
                    })
                    .children(entries.into_iter().take(12).map(|entry| {
                        div()
                            .p_2()
                            .rounded_xl()
                            .bg(theme.card_bg)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(format!(
                                        "{} · {} (rv. {} → {})",
                                        entry.lo_type,
                                        entry.source.label(),
                                        entry
                                            .from_revision
                                            .map(|r| r.to_string())
                                            .unwrap_or_else(|| "?".into()),
                                        entry
                                            .to_revision
                                            .map(|r| r.to_string())
                                            .unwrap_or_else(|| "?".into()),
                                    ))
                                    .child(entry.timestamp.format("%H:%M:%S UTC").to_string()),
                            )
                            .children(entry.diffs.into_iter().take(6).map(|d| {
                                let (badge, color, detail) = match d.kind {
                                    FieldDiffKind::Added => (
                                        "+",
                                        theme.success,
                                        format!("{} = {}", d.label, d.new_value.unwrap_or_default()),
                                    ),
                                    FieldDiffKind::Modified => (
                                        "~",
                                        theme.warning,
                                        format!(
                                            "{}: {} → {}",
                                            d.label,
                                            d.old_value.unwrap_or_default(),
                                            d.new_value.unwrap_or_default()
                                        ),
                                    ),
                                    FieldDiffKind::Removed => (
                                        "-",
                                        theme.danger,
                                        format!("{} (was {})", d.label, d.old_value.unwrap_or_default()),
                                    ),
                                };
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_xs()
                                    .child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(color)
                                            .text_color(rgb(0xffffff))
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .child(badge),
                                    )
                                    .child(detail)
                            }))
                    })),
            )
            // Selected Item Snapshots Timeline
            .when(selected_only && !snapshots.is_empty(), |el| {
                el.child(
                    div()
                        .p_3()
                        .rounded_2xl()
                        .bg(theme.modal_section_bg)
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::BOLD)
                                .child(format!("Captured Snapshots ({})", snapshots.len())),
                        )
                        .children(snapshots.into_iter().take(8).map(|snap| {
                            div()
                                .p_1p5()
                                .rounded_xl()
                                .bg(theme.card_bg)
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
                                .child(snap.captured_at.format("%Y-%m-%d %H:%M:%S UTC").to_string())
                        })),
                )
            })
    }

    fn render_network_io_modal(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = self.theme();
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_sm().font_weight(gpui::FontWeight::BOLD).child("Save Network JSON"))
                    .child(
                        div()
                            .id("export-network-btn")
                            .cursor_pointer()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .text_color(rgb(0xffffff))
                            .text_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let doc = export_canvas_document(
                                    &this.nodes,
                                    &this.edges,
                                    this.viewport,
                                );
                                if let Ok(json) = serde_json::to_string_pretty(&doc) {
                                    cx.write_to_clipboard(ClipboardItem::new_string(json));
                                    this.show_toast(
                                        "Network JSON copied to clipboard (compatible with nf-*.json)",
                                        false,
                                        cx,
                                    );
                                }
                            }))
                            .child("Copy Network JSON to Clipboard"),
                    ),
            )
            .child(
                div()
                    .p_3()
                    .rounded_2xl()
                    .bg(theme.modal_section_bg)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child("Restore Network JSON (supports legacy nf-*.json)"),
                    )
                    .child(self.modal_forms.network_json_input.clone())
                    .child(
                        div()
                            .id("restore-network-btn")
                            .cursor_pointer()
                            .py_2()
                            .rounded_full()
                            .bg(theme.accent)
                            .text_color(rgb(0xffffff))
                            .text_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let raw = this
                                    .modal_forms
                                    .network_json_input
                                    .read(cx)
                                    .text()
                                    .to_string();
                                match serde_json::from_str::<CanvasDocument>(&raw) {
                                    Ok(doc) => {
                                        this.active_modal = ActiveModal::None;
                                        this.load_canvas_document(doc, cx);
                                        this.show_toast("Network restored!", false, cx);
                                    }
                                    Err(e) => {
                                        this.show_toast(format!("Invalid JSON: {e}"), true, cx);
                                    }
                                }
                            }))
                            .child("Restore Network"),
                    ),
            )
    }
}
