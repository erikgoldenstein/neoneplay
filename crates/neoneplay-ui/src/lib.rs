pub mod canvas;
pub mod header;
pub mod icons;
pub mod modals;
pub mod runtime;
pub mod selectable_text;
pub mod shadcn;
pub mod state;
pub mod text_input;
pub mod theme;

use chrono::Utc;
use gpui::{
    AnimationExt, App, ClipboardItem, Context, Entity, FocusHandle, InteractiveElement,
    KeyDownEvent, ParentElement, Render, ScrollHandle, Styled, Window, div, prelude::*, px, rgb,
};
use neoneplay_auth::{AuthCredentials, AuthMethod, SecretBundle, ServerConfig, TokenManager};
use neoneplay_core::{
    CanvasDocument, CanvasEdge, CanvasPoint, CanvasViewport, ChangeHistoryEntry,
    CreateAccessDelegationInput, CreateLogisticsEventInput, CreateSubscriptionInput,
    CreateVerificationInput, HistorySource, LoSnapshot, OneRecordClient, PropertyRow,
    RequestStatus, StagedChange, StagedOp, build_change_payload, diff_property_rows,
    flatten_properties,
    jsonld::{expand_iri, is_valid_http_url},
};
use neoneplay_ontology::{CustomOntologySource, OntologyRegistry, OntologyVersion, XSD_NS};
use neoneplay_storage::{AppConfig, CanvasDragMode, ThemeMode};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use uuid::Uuid;

use crate::state::{
    CARD_WIDTH, CanvasHistorySnapshot, CanvasUndoStack, CardDragState, ExpansionState,
    HEADER_HEIGHT, HistoryViewMode, HubState, LinkedSearchObject, LoNodeState, MarqueeSelection,
    MenuTab, NotificationEntry, PendingSearchFocus, SearchLineHighlight, SearchMatch, SlashCommand,
    ToastMessage, WorkflowSubTab, compute_focus_viewport, compute_optimal_layout,
    fit_viewport_to_nodes, match_linked_object_full_text, match_loaded_node_full_text,
    matching_slash_commands, parse_notification_timeout_secs, parse_search_linked_depth,
    required_edge_gap_x, resolve_slash_command, sanitize_viewport, short_iri_name, short_uri_tail,
    tab_complete_slash_command,
};
use crate::text_input::SimpleTextInput;
use crate::theme::Theme;

/// Form state for the Server Manager modal.
pub struct ServerForm {
    pub editing_id: Option<Uuid>,
    pub org_name: Entity<SimpleTextInput>,
    pub base_url: Entity<SimpleTextInput>,
    pub color: String,
    pub auth_kind: ServerAuthKind,
    pub use_proxy: bool,
    pub auto_accept: bool,
    pub static_token: Entity<SimpleTextInput>,
    pub token_url: Entity<SimpleTextInput>,
    pub issuer_url: Entity<SimpleTextInput>,
    pub client_id: Entity<SimpleTextInput>,
    pub client_secret: Entity<SimpleTextInput>,
    pub scopes: Entity<SimpleTextInput>,
    pub idp_hint: Entity<SimpleTextInput>,
    pub proxy_url_input: Entity<SimpleTextInput>,
    // Custom extension ontology inputs
    pub custom_ont_name: Entity<SimpleTextInput>,
    pub custom_ont_prefix: Entity<SimpleTextInput>,
    pub custom_ont_ttl: Entity<SimpleTextInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerAuthKind {
    None,
    StaticBearer,
    ClientCredentials,
    OidcPkceSso,
}

impl ServerAuthKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "No Auth",
            Self::StaticBearer => "Static Bearer",
            Self::ClientCredentials => "OAuth2 Client Creds",
            Self::OidcPkceSso => "OIDC / SAML SSO (PKCE)",
        }
    }
}

/// Form state for Create LO, Events, and ONE Record 2.3.0 Hub modals.
pub struct ModalForms {
    pub create_lo_class: String,
    pub create_lo_filter: Entity<SimpleTextInput>,
    pub create_lo_server_id: Option<Uuid>,
    // Events / Bulk Events
    pub event_is_status_update: bool,
    pub event_name: Entity<SimpleTextInput>,
    pub event_code: Entity<SimpleTextInput>,
    pub event_time_type: String,
    pub event_org_uri: Entity<SimpleTextInput>,
    pub event_piece_count: Entity<SimpleTextInput>,
    pub event_tm_ref: Entity<SimpleTextInput>,
    // Action Request lookup
    pub action_req_uri_input: Entity<SimpleTextInput>,
    // Subscriptions
    pub sub_subscriber_uri: Entity<SimpleTextInput>,
    pub sub_topic: Entity<SimpleTextInput>,
    pub sub_topic_type: String,
    // Access Delegation
    pub del_partner_uri: Entity<SimpleTextInput>,
    pub del_lo_uri: Entity<SimpleTextInput>,
    pub del_desc: Entity<SimpleTextInput>,
    // Verification Request
    pub ver_lo_uri: Entity<SimpleTextInput>,
    pub ver_desc: Entity<SimpleTextInput>,
    // Network JSON Import/Export
    pub network_json_input: Entity<SimpleTextInput>,
    // UI Settings
    pub notification_timeout_input: Entity<SimpleTextInput>,
    pub search_linked_depth_input: Entity<SimpleTextInput>,
}

/// Inline card property editor state (add new properties from ontology + edit existing values).
pub struct CardEditorState {
    pub adding_on_card: Option<String>,
    pub add_prop_query: Entity<SimpleTextInput>,
    pub add_prop_value: Entity<SimpleTextInput>,
    pub selected_prop_iri: Option<String>,
    pub selected_prop_label: String,
    pub selected_prop_datatype: String,
    pub selected_prop_range_hint: Option<String>,
    pub editing_row: Option<(String, String)>,
    pub edit_row_value: Entity<SimpleTextInput>,
}

/// Root GPUI view for NE:ONE Play.
pub struct NeonePlayApp {
    pub config: AppConfig,
    pub ontology: OntologyRegistry,
    pub client: OneRecordClient,
    pub root_focus_handle: FocusHandle,
    pub search_input: Entity<SimpleTextInput>,
    pub add_node_mode: bool,
    pub nodes: HashMap<String, LoNodeState>,
    pub edges: Vec<CanvasEdge>,
    pub viewport: CanvasViewport,
    pub dragging_node: Option<CardDragState>,
    pub marquee_selection: Option<MarqueeSelection>,
    pub panning_canvas: Option<(f32, f32)>,
    pub pan_start_screen: Option<(f32, f32)>,
    /// Undo / Redo history stack for canvas mutations (moves, opens, deletes, layouts, expansions).
    pub undo_stack: CanvasUndoStack,
    /// Actual world-space card heights measured during GPUI `prepaint` for pixel-exact edge anchors.
    pub measured_card_heights: Rc<RefCell<HashMap<String, f32>>>,
    pub next_z_index: u64,
    pub active_menu: Option<MenuTab>,
    pub prev_menu_tab: MenuTab,
    pub closing_menu: Option<MenuTab>,
    pub menu_anim_seq: u64,
    pub tab_anim_seq: u64,
    pub watch_anim_seq: u64,
    pub live_watch_gen: u64,
    pub viewport_save_seq: u64,
    pub viewport_save_pending: bool,
    pub viewport_anim_gen: u64,
    pub last_viewport_size: Cell<(f32, f32)>,
    pub theme_anim_seq: u64,
    /// Current resolved OS / browser dark-mode preference (used when `config.theme_mode == System`).
    pub system_dark_mode: bool,
    pub history_mode: HistoryViewMode,
    pub workflow_tab: WorkflowSubTab,
    pub server_form: ServerForm,
    pub modal_forms: ModalForms,
    pub card_editor: CardEditorState,
    pub hub: HubState,
    pub toasts: Vec<ToastMessage>,
    /// Indefinite log of all notifications shown in the right-side Notification Center.
    pub notification_history: Vec<NotificationEntry>,
    pub unread_notifications: usize,
    pub notification_center_open: bool,
    pub notification_center_closing: bool,
    pub notification_center_anim_seq: u64,
    /// Linked Logistics Objects discovered via background BFS crawling (for deep full-text search).
    pub linked_search_cache: HashMap<String, LinkedSearchObject>,
    pub linked_search_in_flight: bool,
    pub linked_search_gen: u64,
    pub linked_search_crawled_depth: u32,
    pub search_results_dismissed: bool,
    /// Highlighted option index in the active search results / slash-command dropdown (defaults to 0).
    pub search_selected_idx: usize,
    pub last_search_query: String,
    pub search_results_scroll_handle: ScrollHandle,
    pub slash_cmd_scroll_handle: ScrollHandle,
    /// Active 2s soft background pulse on the matched line (or card header) after jumping from search.
    pub search_line_highlight: Option<SearchLineHighlight>,
    pub search_highlight_seq: u64,
    /// Pending search focus for a linked object that is currently fetching.
    pub pending_search_focus: Option<PendingSearchFocus>,
}

/// Detect whether the host OS or browser prefers dark mode.
pub fn detect_system_dark_mode(window: Option<&Window>) -> bool {
    #[cfg(target_family = "wasm")]
    {
        if let Some(matches) = web_sys::window()
            .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
            .map(|mql| mql.matches())
        {
            return matches;
        }
    }
    window
        .map(|w| {
            matches!(
                w.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            )
        })
        .unwrap_or(false)
}

impl NeonePlayApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let config = neoneplay_storage::load_config().unwrap_or_default();
        let system_dark_mode = detect_system_dark_mode(None);
        let initial_dark = match config.theme_mode {
            ThemeMode::System => system_dark_mode,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        };
        text_input::set_input_dark_mode(initial_dark);
        let token_mgr = TokenManager::new(config.proxy_url.clone());

        for srv in &config.servers {
            token_mgr.upsert_server(srv.clone());
            let secret = neoneplay_storage::load_secret(srv.id);
            token_mgr.set_credentials(srv.id, AuthCredentials::from(secret));
        }
        for prof in &config.auth_profiles {
            token_mgr.upsert_profile(prof.clone());
            let secret = neoneplay_storage::load_secret(prof.id);
            token_mgr.set_credentials(prof.id, AuthCredentials::from(secret));
        }

        let client = OneRecordClient::new(token_mgr);

        let search_app_weak = cx.weak_entity();
        let search_nav_weak = cx.weak_entity();
        let search_tab_weak = cx.weak_entity();
        let search_input = cx.new(|cx| {
            let mut inp = SimpleTextInput::new(
                "Search, paste ONE Record URI, or type /command...",
                false,
                cx,
            )
            .borderless();
            inp.on_tab = Some(Box::new(move |val, _, cx| {
                let raw = val.trim();
                if raw.starts_with('/') {
                    if let Ok(Some(completed)) = search_tab_weak.update(cx, |app, _| {
                        let cmds = matching_slash_commands(raw);
                        if !cmds.is_empty() && app.search_selected_idx > 0 {
                            let idx = app.search_selected_idx.min(cmds.len() - 1);
                            let picked = cmds[idx].name;
                            if !picked.eq_ignore_ascii_case(raw) {
                                return Some(picked.to_string());
                            }
                        }
                        tab_complete_slash_command(val).map(ToString::to_string)
                    }) {
                        return Some(completed);
                    }
                }
                tab_complete_slash_command(val).map(ToString::to_string)
            }));
            inp.on_arrow_nav = Some(Box::new(move |val, delta, _, cx| {
                search_nav_weak
                    .update(cx, |app, cx| app.move_search_selection(val, delta, cx))
                    .unwrap_or(false)
            }));
            inp.on_submit = Some(Box::new(move |val, window, cx| {
                let raw = val.trim().to_string();
                if raw.starts_with('/') {
                    let _ = search_app_weak.update(cx, |app, cx| {
                        let cmd_matches = matching_slash_commands(&raw);
                        let cmd_to_run = if !cmd_matches.is_empty() {
                            let idx = app.search_selected_idx.min(cmd_matches.len() - 1);
                            cmd_matches[idx].name.to_string()
                        } else {
                            raw.clone()
                        };
                        app.execute_slash_command(&cmd_to_run, false, window, cx);
                        // Defer clearing search_input so we never re-entrantly borrow it inside handle_key_down
                        cx.spawn(async move |this, cx| {
                            let _ = this.update(cx, |app, cx| {
                                app.search_input.update(cx, |i, cx| i.set_value("", cx));
                            });
                        })
                        .detach();
                    });
                } else if is_valid_http_url(&raw) {
                    let _ = search_app_weak.update(cx, |app, cx| {
                        let pos = CanvasPoint {
                            x: (200.0 - app.viewport.x) / app.viewport.zoom
                                + (app.nodes.len() as f32) * 32.0,
                            y: (140.0 - app.viewport.y) / app.viewport.zoom
                                + (app.nodes.len() as f32) * 24.0,
                        };
                        app.record_undo_snapshot("Add card");
                        app.add_and_fetch_lo(raw.clone(), pos, cx);
                        app.add_node_mode = false;
                        cx.spawn(async move |this, cx| {
                            let _ = this.update(cx, |app, cx| {
                                app.search_input.update(cx, |i, cx| i.set_value("", cx));
                            });
                        })
                        .detach();
                    });
                } else if !raw.is_empty() {
                    let _ = search_app_weak.update(cx, |app, cx| {
                        let matches = app.collect_search_matches(&raw);
                        if !matches.is_empty() {
                            let idx = app.search_selected_idx.min(matches.len() - 1);
                            let picked = matches.into_iter().nth(idx).unwrap();
                            app.focus_or_spawn_search_result(
                                picked.uri,
                                picked.matched_row_id,
                                raw.clone(),
                                window,
                                cx,
                            );
                        }
                    });
                }
            }));
            inp
        });
        let proxy_default = config.proxy_url.clone().unwrap_or_default();
        let notif_timeout_default = config.notification_timeout_secs.max(1).to_string();
        let search_depth_default = config.search_linked_depth.clamp(1, 10).to_string();

        let server_form = ServerForm {
            editing_id: None,
            org_name: cx.new(|cx| SimpleTextInput::new("Organization Name (e.g. AIRLINE XYZ)", false, cx)),
            base_url: cx.new(|cx| SimpleTextInput::new("https://neone.example.org", false, cx)),
            color: "#E11D48".to_string(),
            auth_kind: ServerAuthKind::None,
            use_proxy: true,
            auto_accept: false,
            static_token: cx.new(|cx| SimpleTextInput::new("Bearer Token", true, cx)),
            token_url: cx.new(|cx| SimpleTextInput::new("https://idp.example.org/realms/neone/protocol/openid-connect/token", false, cx)),
            issuer_url: cx.new(|cx| SimpleTextInput::new("https://idp.example.org/realms/neone", false, cx)),
            client_id: cx.new(|cx| SimpleTextInput::new("neone-client", false, cx)),
            client_secret: cx.new(|cx| SimpleTextInput::new("Client Secret (optional for PKCE)", true, cx)),
            scopes: cx.new(|cx| SimpleTextInput::new("openid profile offline_access", false, cx).with_value("openid profile offline_access")),
            idp_hint: cx.new(|cx| SimpleTextInput::new("SAML Broker IdP Hint (optional, e.g. corp-saml)", false, cx)),
            proxy_url_input: cx.new(|cx| SimpleTextInput::new("http://127.0.0.1:8088", false, cx).with_value(proxy_default)),
            custom_ont_name: cx.new(|cx| SimpleTextInput::new("Extension Name (e.g. Internal Cargo Ext)", false, cx)),
            custom_ont_prefix: cx.new(|cx| SimpleTextInput::new("Prefix (e.g. corp)", false, cx)),
            custom_ont_ttl: cx.new(|cx| SimpleTextInput::new("Paste Turtle (.ttl) extension ontology...", false, cx)),
        };

        let app_weak = cx.weak_entity();
        let notification_timeout_input = cx.new(|cx| {
            let mut inp = SimpleTextInput::new("5", false, cx).with_value(notif_timeout_default);
            inp.on_submit = Some(Box::new(move |val, _, cx| {
                let raw = val.to_string();
                let _ = app_weak.update(cx, |app, cx| {
                    app.apply_notification_timeout(&raw, false, cx);
                });
            }));
            inp
        });
        let depth_app_weak = cx.weak_entity();
        let search_linked_depth_input = cx.new(|cx| {
            let mut inp = SimpleTextInput::new("3", false, cx).with_value(search_depth_default);
            inp.on_submit = Some(Box::new(move |val, _, cx| {
                let raw = val.to_string();
                let _ = depth_app_weak.update(cx, |app, cx| {
                    app.apply_search_linked_depth(&raw, false, cx);
                });
            }));
            inp
        });

        let first_server_id = config.servers.first().map(|s| s.id);
        let modal_forms = ModalForms {
            create_lo_class: "Shipment".to_string(),
            create_lo_filter: cx.new(|cx| SimpleTextInput::new("Filter Cargo 3.3.0 classes...", false, cx)),
            create_lo_server_id: first_server_id,
            event_is_status_update: false,
            event_name: cx.new(|cx| SimpleTextInput::new("Event Name (e.g. Departed)", false, cx)),
            event_code: cx.new(|cx| SimpleTextInput::new("Event Code (e.g. DEP, RCF, DLV)", false, cx)),
            event_time_type: "ACTUAL".to_string(),
            event_org_uri: cx.new(|cx| SimpleTextInput::new("Recording Organization URI (optional)", false, cx)),
            event_piece_count: cx.new(|cx| SimpleTextInput::new("Recorded Piece Count (StatusUpdateEvent)", false, cx)),
            event_tm_ref: cx.new(|cx| SimpleTextInput::new("Transport Movement Ref (e.g. LH400)", false, cx)),
            action_req_uri_input: cx.new(|cx| SimpleTextInput::new("Paste ActionRequest URI to inspect...", false, cx)),
            sub_subscriber_uri: cx.new(|cx| SimpleTextInput::new("Subscriber Callback Base URI", false, cx)),
            sub_topic: cx.new(|cx| SimpleTextInput::new("Topic (LO URI or cargo:Shipment)", false, cx)),
            sub_topic_type: "LOGISTICS_OBJECT_IDENTIFIER".to_string(),
            del_partner_uri: cx.new(|cx| SimpleTextInput::new("Partner Organization / Agent URI", false, cx)),
            del_lo_uri: cx.new(|cx| SimpleTextInput::new("Target Logistics Object URI", false, cx)),
            del_desc: cx.new(|cx| SimpleTextInput::new("Delegation description", false, cx)),
            ver_lo_uri: cx.new(|cx| SimpleTextInput::new("Logistics Object URI to verify", false, cx)),
            ver_desc: cx.new(|cx| SimpleTextInput::new("Verification description / anomaly note", false, cx)),
            network_json_input: cx.new(|cx| SimpleTextInput::new("Paste nf-*.json network payload to restore...", false, cx)),
            notification_timeout_input,
            search_linked_depth_input,
        };

        let card_editor = CardEditorState {
            adding_on_card: None,
            add_prop_query: cx
                .new(|cx| SimpleTextInput::new("Search or enter property...", false, cx)),
            add_prop_value: cx.new(|cx| SimpleTextInput::new("Property value...", false, cx)),
            selected_prop_iri: None,
            selected_prop_label: String::new(),
            selected_prop_datatype: format!("{XSD_NS}string"),
            selected_prop_range_hint: None,
            editing_row: None,
            edit_row_value: cx.new(|cx| SimpleTextInput::new("New value...", false, cx)),
        };

        cx.observe(&search_input, |this, inp, cx| {
            let raw = inp.read(cx).text().trim().to_string();
            if raw != this.last_search_query {
                this.last_search_query = raw.clone();
                this.search_selected_idx = 0;
                this.search_results_dismissed = false;
                this.search_results_scroll_handle.scroll_to_item(0);
                this.slash_cmd_scroll_handle.scroll_to_item(0);
            }
            let is_text_query = !raw.is_empty() && !raw.starts_with('/') && !is_valid_http_url(&raw);
            let target_depth = this.config.search_linked_depth.clamp(1, 10);
            if is_text_query
                && this.config.search_linked_objects
                && !this.linked_search_in_flight
                && this.linked_search_crawled_depth < target_depth
                && !this.nodes.is_empty()
            {
                this.start_linked_search_crawl(cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe(&modal_forms.create_lo_filter, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&card_editor.add_prop_query, |_, _, cx| cx.notify())
            .detach();

        let ontology = OntologyRegistry::compose(
            &config.enabled_ontology_versions,
            &config.custom_ontologies,
        );

        let mut app = Self {
            config,
            ontology,
            client,
            root_focus_handle: cx.focus_handle(),
            search_input,
            add_node_mode: false,
            nodes: HashMap::new(),
            edges: Vec::new(),
            viewport: CanvasViewport::default(),
            dragging_node: None,
            marquee_selection: None,
            panning_canvas: None,
            pan_start_screen: None,
            undo_stack: CanvasUndoStack::default(),
            measured_card_heights: Rc::new(RefCell::new(HashMap::new())),
            next_z_index: 1,
            active_menu: None,
            prev_menu_tab: MenuTab::Servers,
            closing_menu: None,
            menu_anim_seq: 0,
            tab_anim_seq: 0,
            watch_anim_seq: 0,
            live_watch_gen: 0,
            viewport_save_seq: 0,
            viewport_save_pending: false,
            viewport_anim_gen: 0,
            last_viewport_size: Cell::new((1400.0, 900.0)),
            theme_anim_seq: 0,
            system_dark_mode,
            history_mode: HistoryViewMode::AllOpenData,
            workflow_tab: WorkflowSubTab::ActionRequests,
            server_form,
            modal_forms,
            card_editor,
            hub: HubState::default(),
            toasts: Vec::new(),
            notification_history: Vec::new(),
            unread_notifications: 0,
            notification_center_open: false,
            notification_center_closing: false,
            notification_center_anim_seq: 0,
            linked_search_cache: HashMap::new(),
            linked_search_in_flight: false,
            linked_search_gen: 0,
            linked_search_crawled_depth: 0,
            search_results_dismissed: false,
            search_selected_idx: 0,
            last_search_query: String::new(),
            search_results_scroll_handle: ScrollHandle::new(),
            slash_cmd_scroll_handle: ScrollHandle::new(),
            search_line_highlight: None,
            search_highlight_seq: 0,
            pending_search_focus: None,
        };

        // Restore last canvas if present
        if let Some(doc) = app.config.last_canvas.clone() {
            app.load_canvas_document(doc, cx);
        }

        app
    }

    pub fn is_dark_mode(&self) -> bool {
        match self.config.theme_mode {
            ThemeMode::System => self.system_dark_mode,
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
        }
    }

    pub fn theme(&self) -> Theme {
        Theme::for_mode(self.is_dark_mode())
    }

    pub fn persist_config(&mut self) {
        self.viewport = sanitize_viewport(self.viewport);
        self.config.last_canvas = Some(crate::state::export_canvas_document(
            &self.nodes,
            &self.edges,
            self.viewport,
        ));
        #[cfg(not(target_family = "wasm"))]
        {
            let cfg = self.config.clone();
            std::thread::spawn(move || {
                if let Err(e) = neoneplay_storage::save_config(&cfg) {
                    tracing::warn!("Failed saving config: {e}");
                }
            });
        }
        #[cfg(target_family = "wasm")]
        {
            if let Err(e) = neoneplay_storage::save_config(&self.config) {
                tracing::warn!("Failed saving config: {e}");
            }
        }
    }

    /// Debounced viewport persistence so continuous wheel/pinch zoom keeps at most one timer task.
    pub fn schedule_viewport_persist(&mut self, cx: &mut Context<Self>) {
        self.viewport_save_seq = self.viewport_save_seq.wrapping_add(1);
        if self.viewport_save_pending {
            return;
        }
        self.viewport_save_pending = true;
        let mut last_seq = self.viewport_save_seq;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(400))
                    .await;
                let done = this
                    .update(cx, |app, _| {
                        if app.viewport_save_seq == last_seq {
                            app.viewport_save_pending = false;
                            app.persist_config();
                            true
                        } else {
                            last_seq = app.viewport_save_seq;
                            false
                        }
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn invalidate_card_height(&self, uri: &str) {
        self.measured_card_heights.borrow_mut().remove(uri);
    }

    /// Capture the current canvas state onto the undo stack before a user-initiated mutation.
    pub fn record_undo_snapshot(&mut self, description: impl Into<String>) {
        self.undo_stack.push(CanvasHistorySnapshot {
            description: description.into(),
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            selected_nodes: self.hub.selected_nodes.clone(),
            selected_lo_uri: self.hub.selected_lo_uri.clone(),
        });
    }

    /// Capture a pre-drag snapshot using each dragged card's starting position (called on drag end).
    pub fn record_undo_snapshot_with_positions(
        &mut self,
        description: impl Into<String>,
        initial_positions: &[(String, CanvasPoint)],
    ) {
        let mut nodes_before = self.nodes.clone();
        for (uri, pos) in initial_positions {
            if let Some(n) = nodes_before.get_mut(uri) {
                n.position = *pos;
            }
        }
        self.undo_stack.push(CanvasHistorySnapshot {
            description: description.into(),
            nodes: nodes_before,
            edges: self.edges.clone(),
            selected_nodes: self.hub.selected_nodes.clone(),
            selected_lo_uri: self.hub.selected_lo_uri.clone(),
        });
    }

    fn apply_history_snapshot(&mut self, snap: CanvasHistorySnapshot, cx: &mut Context<Self>) {
        self.nodes = snap.nodes;
        self.edges = snap.edges;
        self.hub.selected_nodes = snap.selected_nodes;
        self.hub.selected_lo_uri = snap.selected_lo_uri;
        self.measured_card_heights.borrow_mut().clear();
        self.dragging_node = None;
        self.marquee_selection = None;
        self.card_editor.adding_on_card = None;
        self.card_editor.editing_row = None;
        self.linked_search_crawled_depth = 0;
        self.next_z_index = self
            .nodes
            .values()
            .map(|n| n.z_index)
            .max()
            .unwrap_or(0)
            .max(1);
        self.persist_config();
        cx.notify();
    }

    /// Undo the latest canvas action (`Cmd+Z` / `Ctrl+Z`).
    pub fn undo_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.undo_stack.pop_undo(
            self.nodes.clone(),
            self.edges.clone(),
            self.hub.selected_nodes.clone(),
            self.hub.selected_lo_uri.clone(),
        ) else {
            return;
        };
        let desc = prev.description.clone();
        self.apply_history_snapshot(prev, cx);
        self.show_toast(format!("Undid: {desc}"), false, cx);
    }

    /// Redo the most recently undone canvas action (`Cmd+Shift+Z` / `Ctrl+Shift+Z` / `Ctrl+Y`).
    pub fn redo_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.undo_stack.pop_redo(
            self.nodes.clone(),
            self.edges.clone(),
            self.hub.selected_nodes.clone(),
            self.hub.selected_lo_uri.clone(),
        ) else {
            return;
        };
        let desc = next.description.clone();
        self.apply_history_snapshot(next, cx);
        self.show_toast(format!("Redid: {desc}"), false, cx);
    }

    pub fn show_toast(&mut self, text: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        let id = Uuid::new_v4();
        let msg = text.into();
        let initial_seq = 1;

        // Always record indefinitely in the side Notification Center (newest first)
        self.notification_history.insert(
            0,
            NotificationEntry {
                id,
                text: msg.clone(),
                is_error,
                timestamp: Utc::now().format("%H:%M:%S").to_string(),
            },
        );
        if !self.notification_center_open {
            self.unread_notifications = self.unread_notifications.saturating_add(1);
            self.toasts.insert(
                0,
                ToastMessage {
                    id,
                    text: msg,
                    is_error,
                    hovered: false,
                    timer_seq: initial_seq,
                    dismissing: false,
                },
            );
            self.toasts.truncate(5);
            self.schedule_toast_dismiss(id, initial_seq, cx);
        }
        cx.notify();
    }

    fn schedule_toast_dismiss(&self, id: Uuid, seq: u64, cx: &mut Context<Self>) {
        let secs = self.config.notification_timeout_secs.max(1);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(secs))
                .await;
            let _ = this.update(cx, |app, cx| {
                let should_dismiss = app.toasts.iter().any(|t| {
                    t.id == id && t.timer_seq == seq && !t.hovered && !t.dismissing
                });
                if should_dismiss {
                    app.dismiss_toast(id, cx);
                }
            });
        })
        .detach();
    }

    pub fn set_toast_hovered(&mut self, id: Uuid, hovered: bool, cx: &mut Context<Self>) {
        let next_seq = {
            let Some(toast) = self.toasts.iter_mut().find(|t| t.id == id && !t.dismissing) else {
                return;
            };
            if toast.hovered == hovered {
                return;
            }
            toast.hovered = hovered;
            toast.timer_seq = toast.timer_seq.wrapping_add(1);
            toast.timer_seq
        };
        if !hovered {
            self.schedule_toast_dismiss(id, next_seq, cx);
        }
        cx.notify();
    }

    /// Dismiss a floating toast with a smooth swipe-out transition to the right.
    pub fn dismiss_toast(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let started = if let Some(toast) = self.toasts.iter_mut().find(|t| t.id == id) {
            if toast.dismissing {
                false
            } else {
                toast.dismissing = true;
                toast.hovered = false;
                toast.timer_seq = toast.timer_seq.wrapping_add(1);
                true
            }
        } else {
            false
        };
        if !started {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(260))
                .await;
            let _ = this.update(cx, |app, cx| {
                app.toasts.retain(|t| t.id != id);
                cx.notify();
            });
        })
        .detach();
    }

    pub fn toggle_notification_center(&mut self, cx: &mut Context<Self>) {
        if self.notification_center_open {
            self.close_notification_center(cx);
        } else {
            self.active_menu = None;
            self.closing_menu = None;
            self.search_results_dismissed = true;
            self.notification_center_closing = false;
            self.notification_center_open = true;
            self.notification_center_anim_seq = self.notification_center_anim_seq.wrapping_add(1);
            self.unread_notifications = 0;
            // Clear transient floating toasts when opening the center (they're all in history)
            self.toasts.clear();
            cx.notify();
        }
    }

    pub fn close_notification_center(&mut self, cx: &mut Context<Self>) {
        if !self.notification_center_open {
            return;
        }
        self.notification_center_open = false;
        self.notification_center_closing = true;
        self.notification_center_anim_seq = self.notification_center_anim_seq.wrapping_add(1);
        let seq = self.notification_center_anim_seq;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(260))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.notification_center_anim_seq == seq {
                    app.notification_center_closing = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn remove_notification_history_item(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.notification_history.retain(|n| n.id != id);
        cx.notify();
    }

    pub fn clear_notification_history(&mut self, cx: &mut Context<Self>) {
        self.notification_history.clear();
        self.unread_notifications = 0;
        cx.notify();
    }

    pub fn set_notification_timeout(
        &mut self,
        secs: u64,
        sync_input: bool,
        cx: &mut Context<Self>,
    ) {
        self.config.notification_timeout_secs = secs;
        if sync_input {
            self.modal_forms
                .notification_timeout_input
                .update(cx, |inp, cx| inp.set_value(secs.to_string(), cx));
        }
        self.persist_config();
        self.show_toast(
            format!("Notifications will auto-dismiss after {secs}s"),
            false,
            cx,
        );
    }

    pub fn apply_notification_timeout(
        &mut self,
        raw: &str,
        sync_input: bool,
        cx: &mut Context<Self>,
    ) {
        match parse_notification_timeout_secs(raw) {
            Ok(secs) => self.set_notification_timeout(secs, sync_input, cx),
            Err(msg) => self.show_toast(msg, true, cx),
        }
    }

    pub fn toggle_search_linked_objects(&mut self, cx: &mut Context<Self>) {
        self.config.search_linked_objects = !self.config.search_linked_objects;
        self.persist_config();
        let depth = self.config.search_linked_depth.clamp(1, 10);
        if self.config.search_linked_objects {
            if !self.nodes.is_empty() && self.linked_search_crawled_depth < depth {
                self.start_linked_search_crawl(cx);
            }
            self.show_toast(
                format!("Linked-object search enabled (up to {depth} levels deep)"),
                false,
                cx,
            );
        } else {
            self.linked_search_gen = self.linked_search_gen.wrapping_add(1);
            self.linked_search_in_flight = false;
            self.show_toast("Searching loaded canvas objects only", false, cx);
        }
        cx.notify();
    }

    pub fn set_search_linked_depth(
        &mut self,
        depth: u32,
        sync_input: bool,
        cx: &mut Context<Self>,
    ) {
        let clamped = depth.clamp(1, 10);
        self.config.search_linked_depth = clamped;
        if sync_input {
            self.modal_forms
                .search_linked_depth_input
                .update(cx, |inp, cx| inp.set_value(clamped.to_string(), cx));
        }
        self.persist_config();
        if self.config.search_linked_objects
            && !self.nodes.is_empty()
            && self.linked_search_crawled_depth < clamped
        {
            self.start_linked_search_crawl(cx);
        }
        self.show_toast(
            format!("Linked search depth set to {clamped} level(s)"),
            false,
            cx,
        );
        cx.notify();
    }

    pub fn apply_search_linked_depth(
        &mut self,
        raw: &str,
        sync_input: bool,
        cx: &mut Context<Self>,
    ) {
        match parse_search_linked_depth(raw) {
            Ok(depth) => self.set_search_linked_depth(depth, sync_input, cx),
            Err(msg) => self.show_toast(msg, true, cx),
        }
    }

    /// Background BFS crawl of linked Logistics Objects up to `config.search_linked_depth` hops
    /// from all currently loaded canvas cards. Streams discovered objects into `linked_search_cache`
    /// level-by-level with cycle prevention and bounded concurrency.
    pub fn start_linked_search_crawl(&mut self, cx: &mut Context<Self>) {
        if !self.config.search_linked_objects || self.nodes.is_empty() {
            return;
        }
        let max_depth = self.config.search_linked_depth.clamp(1, 10);
        self.linked_search_gen = self.linked_search_gen.wrapping_add(1);
        let crawl_gen = self.linked_search_gen;
        self.linked_search_in_flight = true;

        let loaded_uris: std::collections::HashSet<String> = self.nodes.keys().cloned().collect();
        let initial_frontier: Vec<(String, String, String, String)> = self
            .nodes
            .iter()
            .flat_map(|(parent_uri, node)| {
                node.links.iter().map(move |link| {
                    (
                        link.target_uri.clone(),
                        parent_uri.clone(),
                        link.label.clone(),
                        link.predicate_iri.clone(),
                    )
                })
            })
            .collect();
        let existing_cache = self.linked_search_cache.clone();
        let client = self.client.clone();
        let ontology = self.ontology.clone();

        cx.notify();

        cx.spawn(async move |this, cx| {
            const MAX_CRAWL_NODES: usize = 120;
            const BATCH_SIZE: usize = 6;

            let mut visited = loaded_uris;
            let mut cache = existing_cache;
            let mut frontier = initial_frontier;
            let mut crawled_count = 0usize;

            for depth in 1..=max_depth {
                if frontier.is_empty() || crawled_count >= MAX_CRAWL_NODES {
                    break;
                }

                // Deduplicate current depth frontier against already-visited URIs
                let mut level_targets: Vec<(String, String, String, String)> = Vec::new();
                for item in frontier {
                    if !is_valid_http_url(&item.0) || !visited.insert(item.0.clone()) {
                        continue;
                    }
                    level_targets.push(item);
                    crawled_count += 1;
                    if crawled_count >= MAX_CRAWL_NODES {
                        break;
                    }
                }

                let mut next_frontier: Vec<(String, String, String, String)> = Vec::new();
                let mut to_fetch: Vec<(String, String, String, String)> = Vec::new();

                for (uri, parent_uri, edge_label, pred_iri) in level_targets {
                    if let Some(cached) = cache.get_mut(&uri) {
                        if depth < cached.depth {
                            cached.depth = depth;
                            cached.parent_uri = parent_uri;
                            cached.edge_label = edge_label;
                            cached.predicate_iri = pred_iri;
                        }
                        if depth < max_depth {
                            for link in &cached.links {
                                next_frontier.push((
                                    link.target_uri.clone(),
                                    uri.clone(),
                                    link.label.clone(),
                                    link.predicate_iri.clone(),
                                ));
                            }
                        }
                    } else {
                        to_fetch.push((uri, parent_uri, edge_label, pred_iri));
                    }
                }

                let mut newly_discovered: Vec<LinkedSearchObject> = Vec::new();
                for chunk in to_fetch.chunks(BATCH_SIZE) {
                    let futs = chunk.iter().cloned().map(|(uri, parent_uri, edge_label, pred_iri)| {
                        let c = client.clone();
                        let fetch_uri = uri.clone();
                        async move {
                            let res = runtime::spawn_io(async move {
                                c.get_logistics_object(&fetch_uri, false, None).await
                            })
                            .await;
                            (uri, parent_uri, edge_label, pred_iri, res)
                        }
                    });
                    let batch_results = futures::future::join_all(futs).await;
                    for (uri, parent_uri, edge_label, pred_iri, res) in batch_results {
                        if let Ok(resp) = res {
                            let (rows, links) = flatten_properties(&resp.body, &uri, &ontology);
                            let type_short = resp
                                .type_iri
                                .as_deref()
                                .map(short_iri_name)
                                .unwrap_or_else(|| "LogisticsObject".to_string());
                            let short_id = short_uri_tail(&uri);
                            let host_fallback = url::Url::parse(&uri)
                                .ok()
                                .and_then(|u| u.host_str().map(ToString::to_string))
                                .unwrap_or_else(|| "Unknown Server".into());
                            let raw_body_lower = serde_json::to_string(&resp.body)
                                .map(|s| s.to_lowercase())
                                .unwrap_or_default();
                            if depth < max_depth {
                                for link in &links {
                                    next_frontier.push((
                                        link.target_uri.clone(),
                                        uri.clone(),
                                        link.label.clone(),
                                        link.predicate_iri.clone(),
                                    ));
                                }
                            }
                            let obj = LinkedSearchObject {
                                uri: uri.clone(),
                                depth,
                                parent_uri,
                                edge_label,
                                predicate_iri: pred_iri,
                                type_short,
                                short_id,
                                host_fallback,
                                rows,
                                links,
                                raw_body_lower,
                            };
                            cache.insert(uri, obj.clone());
                            newly_discovered.push(obj);
                        }
                    }

                    // Stream batch results live into UI state; abort early if superseded
                    let keep_going = this
                        .update(cx, |app, cx| {
                            if app.linked_search_gen != crawl_gen || !app.config.search_linked_objects {
                                return false;
                            }
                            for obj in newly_discovered.drain(..) {
                                if !app.nodes.contains_key(&obj.uri) {
                                    app.linked_search_cache.insert(obj.uri.clone(), obj);
                                }
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        return;
                    }
                }

                frontier = next_frontier;
            }

            let _ = this.update(cx, |app, cx| {
                if app.linked_search_gen == crawl_gen {
                    app.linked_search_in_flight = false;
                    app.linked_search_crawled_depth = max_depth;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Collect ranked full-text search matches across all loaded canvas objects, and (when enabled)
    /// across crawled linked objects up to `config.search_linked_depth` hops away.
    pub fn collect_search_matches(&self, query: &str) -> Vec<SearchMatch> {
        let q = query.trim();
        if q.is_empty() || q.starts_with('/') || is_valid_http_url(q) {
            return Vec::new();
        }
        let mut results: Vec<SearchMatch> = Vec::new();

        for node in self.nodes.values() {
            let org_name = self
                .find_server_for_uri(&node.uri)
                .map(|s| s.org_name.as_str())
                .unwrap_or(node.host_fallback_cached.as_str());
            if let Some(hit) = match_loaded_node_full_text(node, org_name, q) {
                results.push(SearchMatch {
                    uri: node.uri.clone(),
                    type_short: node.type_short_name().to_string(),
                    short_id: node.short_id().to_string(),
                    depth: 0,
                    snippet: hit.snippet,
                    rank: hit.rank,
                    matched_row_id: hit.matched_row_id,
                });
            }
        }

        if self.config.search_linked_objects {
            let max_depth = self.config.search_linked_depth.clamp(1, 10);
            for obj in self.linked_search_cache.values() {
                if obj.depth > max_depth || self.nodes.contains_key(&obj.uri) {
                    continue;
                }
                let org_name = self
                    .find_server_for_uri(&obj.uri)
                    .map(|s| s.org_name.as_str())
                    .unwrap_or(obj.host_fallback.as_str());
                if let Some(hit) = match_linked_object_full_text(obj, org_name, q) {
                    results.push(SearchMatch {
                        uri: obj.uri.clone(),
                        type_short: obj.type_short.clone(),
                        short_id: obj.short_id.clone(),
                        depth: obj.depth,
                        snippet: hit.snippet,
                        rank: hit.rank,
                        matched_row_id: hit.matched_row_id,
                    });
                }
            }
        }

        results.sort_by(|a, b| {
            a.depth
                .cmp(&b.depth)
                .then_with(|| a.rank.cmp(&b.rank))
                .then_with(|| a.type_short.cmp(&b.type_short))
                .then_with(|| a.short_id.cmp(&b.short_id))
        });
        results
    }

    /// Smoothly animate the canvas viewport (pan + zoom) to `target` over ~240ms.
    /// Automatically yields if the user pans, zooms, or starts another transition.
    pub fn animate_viewport_to(&mut self, target: CanvasViewport, cx: &mut Context<Self>) {
        let start = sanitize_viewport(self.viewport);
        let target = sanitize_viewport(target);
        self.viewport_anim_gen = self.viewport_anim_gen.wrapping_add(1);
        let anim_gen = self.viewport_anim_gen;

        if (start.x - target.x).abs() < 0.5
            && (start.y - target.y).abs() < 0.5
            && (start.zoom - target.zoom).abs() < 0.002
        {
            self.viewport = target;
            self.persist_config();
            cx.notify();
            return;
        }

        cx.spawn(async move |this, cx| {
            const STEPS: usize = 15;
            for step in 1..=STEPS {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
                let linear = (step as f32) / (STEPS as f32);
                let ease = 1.0 - (1.0 - linear).powi(3);
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.viewport_anim_gen != anim_gen
                            || app.panning_canvas.is_some()
                            || app.dragging_node.is_some()
                        {
                            return false;
                        }
                        app.viewport = sanitize_viewport(CanvasViewport {
                            x: start.x + (target.x - start.x) * ease,
                            y: start.y + (target.y - start.y) * ease,
                            zoom: start.zoom + (target.zoom - start.zoom) * ease,
                        });
                        if step == STEPS {
                            app.persist_config();
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    /// Trigger a soft 2-second pulsing background highlight on a matched card row (or card header).
    pub fn trigger_search_line_highlight(
        &mut self,
        uri: String,
        row_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.search_highlight_seq = self.search_highlight_seq.wrapping_add(1);
        let seq = self.search_highlight_seq;
        self.search_line_highlight = Some(SearchLineHighlight { uri, row_id, seq });
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2150))
                .await;
            let _ = this.update(cx, |app, cx| {
                if app
                    .search_line_highlight
                    .as_ref()
                    .is_some_and(|h| h.seq == seq)
                {
                    app.search_line_highlight = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Smoothly zoom & center onto a loaded card, expand it if a property row matched, and softly pulse the line.
    pub fn focus_node_in_viewport(
        &mut self,
        uri: &str,
        matched_row_id: Option<String>,
        viewport_size: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        let mut expanded_now = false;
        if let Some(node) = self.nodes.get_mut(uri) {
            if matched_row_id.is_some() && node.expansion != ExpansionState::Expanded {
                let is_adding = self.card_editor.adding_on_card.as_deref() == Some(uri);
                node.prev_body_height = node.estimated_card_height(is_adding);
                node.expansion = ExpansionState::Expanded;
                node.expand_anim_seq = node.expand_anim_seq.wrapping_add(1);
                expanded_now = true;
            }
        } else {
            return;
        }
        if expanded_now {
            self.invalidate_card_height(uri);
        }

        let Some(node) = self.nodes.get(uri) else {
            return;
        };
        let is_adding = self.card_editor.adding_on_card.as_deref() == Some(uri);
        let h = if expanded_now {
            node.estimated_card_height(is_adding)
        } else {
            self.measured_card_heights
                .borrow()
                .get(uri)
                .copied()
                .unwrap_or_else(|| node.estimated_card_height(is_adding))
        };
        let target_vp = compute_focus_viewport(
            node.position,
            CARD_WIDTH,
            h,
            viewport_size.0,
            viewport_size.1,
        );
        self.bring_node_to_front(uri);
        self.hub.selected_lo_uri = Some(uri.to_string());
        self.animate_viewport_to(target_vp, cx);
        self.trigger_search_line_highlight(uri.to_string(), matched_row_id, cx);
    }

    /// Jump to a search result: if already loaded, smoothly zoom & pulse the found line; if discovered
    /// via linked-object search, materialize its connecting path onto the canvas, zoom, and pulse once loaded.
    pub fn focus_or_spawn_search_result(
        &mut self,
        uri: String,
        matched_row_id: Option<String>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_results_dismissed = true;
        self.root_focus_handle.focus(window, cx);
        let vp_sz = window.viewport_size();
        let vw: f32 = vp_sz.width.into();
        let vh: f32 = vp_sz.height.into();
        self.last_viewport_size.set((vw, vh));

        if self.nodes.contains_key(&uri) {
            self.pending_search_focus = None;
            self.focus_node_in_viewport(&uri, matched_row_id, (vw, vh), cx);
            return;
        }

        self.record_undo_snapshot(format!("Open linked '{}'", short_uri_tail(&uri)));
        self.pending_search_focus = Some(PendingSearchFocus {
            uri: uri.clone(),
            query,
            matched_row_id: matched_row_id.clone(),
        });

        // Reconstruct chain from loaded root -> ... -> target via linked_search_cache
        let mut chain: Vec<(String, String, String, String)> = Vec::new();
        let mut cursor = uri.clone();
        let mut seen = std::collections::HashSet::new();
        while !self.nodes.contains_key(&cursor) && seen.insert(cursor.clone()) {
            let Some(cached) = self.linked_search_cache.get(&cursor).cloned() else {
                break;
            };
            let parent = cached.parent_uri.clone();
            chain.push((
                parent.clone(),
                cached.uri,
                cached.edge_label,
                cached.predicate_iri,
            ));
            cursor = parent;
        }
        chain.reverse();

        if chain.is_empty() {
            let pos = CanvasPoint {
                x: (200.0 - self.viewport.x) / self.viewport.zoom,
                y: (140.0 - self.viewport.y) / self.viewport.zoom,
            };
            self.add_and_fetch_lo(uri.clone(), pos, cx);
        } else {
            for (parent_uri, child_uri, edge_label, pred_iri) in chain {
                self.spawn_single_link_inner(
                    &parent_uri,
                    child_uri.clone(),
                    edge_label,
                    Some(pred_iri),
                    cx,
                );
                self.linked_search_cache.remove(&child_uri);
            }
        }
        self.focus_node_in_viewport(&uri, matched_row_id, (vw, vh), cx);
        self.show_toast(
            format!("Opened linked object '{}'", short_uri_tail(&uri)),
            false,
            cx,
        );
    }

    pub fn set_canvas_drag_mode(&mut self, mode: CanvasDragMode, cx: &mut Context<Self>) {
        self.config.canvas_drag_mode = mode;
        self.persist_config();
        let msg = match mode {
            CanvasDragMode::PanDefaultShiftSelect => {
                "Canvas drag: Pan by default · Shift+drag to select multiple cards"
            }
            CanvasDragMode::SelectDefault => {
                "Canvas drag: Multi-select box by default · right/middle or Alt+drag to pan"
            }
        };
        self.show_toast(msg, false, cx);
        cx.notify();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.config.theme_mode = mode;
        let dark = self.is_dark_mode();
        self.config.dark_mode = dark;
        self.theme_anim_seq = self.theme_anim_seq.wrapping_add(1);
        text_input::set_input_dark_mode(dark);
        self.persist_config();
        cx.notify();
    }

    pub fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let next = if self.is_dark_mode() {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        self.set_theme_mode(next, cx);
    }

    pub fn open_menu(&mut self, tab: MenuTab, cx: &mut Context<Self>) {
        if self.active_menu == Some(tab) {
            self.close_menu(cx);
        } else {
            let was_closed = self.active_menu.is_none();
            if let Some(prev) = self.active_menu {
                self.prev_menu_tab = prev;
            } else {
                self.prev_menu_tab = tab;
            }
            self.notification_center_open = false;
            self.notification_center_closing = false;
            self.closing_menu = None;
            self.active_menu = Some(tab);
            if was_closed {
                self.menu_anim_seq = self.menu_anim_seq.wrapping_add(1);
            }
            self.tab_anim_seq = self.tab_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn switch_menu_tab(&mut self, tab: MenuTab, cx: &mut Context<Self>) {
        if self.active_menu != Some(tab) {
            self.prev_menu_tab = self.active_menu.unwrap_or(tab);
            self.active_menu = Some(tab);
            self.tab_anim_seq = self.tab_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    /// Close the unified menu with a smooth 200ms exit transition.
    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.active_menu.take() else {
            return;
        };
        self.closing_menu = Some(prev);
        self.menu_anim_seq = self.menu_anim_seq.wrapping_add(1);
        let seq = self.menu_anim_seq;
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::theme::TRANSITION_DURATION)
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.menu_anim_seq == seq {
                    app.closing_menu = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn find_server_for_uri(&self, uri: &str) -> Option<&ServerConfig> {
        self.config.servers.iter().find(|s| s.matches_uri(uri))
    }

    /// Add a Logistics Object card to the canvas and fetch it asynchronously.
    pub fn add_and_fetch_lo(&mut self, uri: String, pos: CanvasPoint, cx: &mut Context<Self>) {
        if !is_valid_http_url(&uri) {
            self.show_toast("Please enter a valid http(s) ONE Record URI", true, cx);
            return;
        }
        let z = self.next_z_index;
        self.next_z_index = self.next_z_index.wrapping_add(1);
        self.nodes.entry(uri.clone()).or_insert_with(|| {
            let mut n = LoNodeState::new(uri.clone(), pos);
            n.z_index = z;
            n
        });
        self.hub.selected_lo_uri = Some(uri.clone());
        self.persist_config();
        self.fetch_lo(uri, None, cx);
        cx.notify();
    }

    pub fn bring_node_to_front(&mut self, uri: &str) -> bool {
        if let Some(node) = self.nodes.get_mut(uri)
            && node.z_index < self.next_z_index
        {
            self.next_z_index = self.next_z_index.wrapping_add(1);
            node.z_index = self.next_z_index;
            return true;
        }
        false
    }

    pub fn toggle_card_expansion(&mut self, uri: &str, cx: &mut Context<Self>) {
        if self.nodes.contains_key(uri) {
            self.record_undo_snapshot("Toggle card detail");
        }
        if let Some(n) = self.nodes.get_mut(uri) {
            n.prev_body_height = match n.expansion {
                ExpansionState::Closed => 0.0,
                ExpansionState::Folded => 260.0,
                ExpansionState::Expanded => 440.0,
            };
            n.expansion = n.expansion.next();
            n.expand_anim_seq = n.expand_anim_seq.wrapping_add(1);
            if n.expansion == ExpansionState::Closed {
                if self.card_editor.adding_on_card.as_deref() == Some(uri) {
                    self.card_editor.adding_on_card = None;
                }
                if self
                    .card_editor
                    .editing_row
                    .as_ref()
                    .map(|(u, _)| u.as_str())
                    == Some(uri)
                {
                    self.card_editor.editing_row = None;
                }
            }
        }
        self.invalidate_card_height(uri);
        self.bring_node_to_front(uri);
        cx.notify();
    }

    pub fn start_edit_node(&mut self, uri: String, cx: &mut Context<Self>) {
        if let Some(n) = self.nodes.get_mut(&uri) {
            n.in_edit = true;
            if n.expansion == ExpansionState::Closed {
                n.prev_body_height = 0.0;
                n.expansion = ExpansionState::Folded;
                n.expand_anim_seq = n.expand_anim_seq.wrapping_add(1);
            }
        }
        self.invalidate_card_height(&uri);
        self.bring_node_to_front(&uri);
        cx.notify();
    }

    pub fn cancel_edit_node(&mut self, uri: &str, cx: &mut Context<Self>) {
        if let Some(n) = self.nodes.get_mut(uri) {
            n.in_edit = false;
            n.staged_changes.clear();
        }
        if self.card_editor.adding_on_card.as_deref() == Some(uri) {
            self.card_editor.adding_on_card = None;
        }
        if self
            .card_editor
            .editing_row
            .as_ref()
            .map(|(u, _)| u.as_str())
            == Some(uri)
        {
            self.card_editor.editing_row = None;
        }
        self.invalidate_card_height(uri);
        cx.notify();
    }

    pub fn open_add_property(&mut self, uri: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.card_editor.adding_on_card.as_deref() == Some(uri.as_str()) {
            self.card_editor.adding_on_card = None;
            self.invalidate_card_height(&uri);
            cx.notify();
            return;
        }
        self.card_editor.editing_row = None;
        self.card_editor.adding_on_card = Some(uri.clone());
        self.card_editor.selected_prop_iri = None;
        self.card_editor.selected_prop_label.clear();
        self.card_editor.selected_prop_datatype = format!("{XSD_NS}string");
        self.card_editor.selected_prop_range_hint = None;
        self.card_editor
            .add_prop_query
            .update(cx, |inp, cx| inp.set_value("", cx));
        self.card_editor
            .add_prop_value
            .update(cx, |inp, cx| inp.set_value("", cx));
        let fh = self.card_editor.add_prop_query.read(cx).focus_handle.clone();
        window.focus(&fh, cx);
        self.invalidate_card_height(&uri);
        self.bring_node_to_front(&uri);
        cx.notify();
    }

    pub fn select_add_property(
        &mut self,
        prop_iri: String,
        label: String,
        datatype_iri: String,
        range_hint: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.card_editor.selected_prop_iri = Some(prop_iri);
        self.card_editor.selected_prop_label = label.clone();
        self.card_editor.selected_prop_datatype = datatype_iri;
        self.card_editor.selected_prop_range_hint = range_hint;
        self.card_editor
            .add_prop_query
            .update(cx, |inp, cx| inp.set_value(label, cx));
        let fh = self.card_editor.add_prop_value.read(cx).focus_handle.clone();
        window.focus(&fh, cx);
        cx.notify();
    }

    pub fn stage_add_property(&mut self, uri: String, cx: &mut Context<Self>) {
        let query = self
            .card_editor
            .add_prop_query
            .read(cx)
            .text()
            .trim()
            .to_string();
        let value = self
            .card_editor
            .add_prop_value
            .read(cx)
            .text()
            .trim()
            .to_string();

        if query.is_empty() {
            self.show_toast("Select or enter a property name first", true, cx);
            return;
        }
        if value.is_empty() {
            self.show_toast("Enter a value for the new property", true, cx);
            return;
        }

        let (predicate_iri, label, datatype_iri) = if self
            .card_editor
            .selected_prop_iri
            .is_some()
            && self.card_editor.selected_prop_label.eq_ignore_ascii_case(&query)
        {
            (
                self.card_editor.selected_prop_iri.clone().unwrap(),
                self.card_editor.selected_prop_label.clone(),
                self.card_editor.selected_prop_datatype.clone(),
            )
        } else if let Some(prop) = self.ontology.find_property(&query) {
            let dtype = prop
                .ranges
                .first()
                .cloned()
                .unwrap_or_else(|| format!("{XSD_NS}string"));
            (prop.iri.clone(), prop.local_name.clone(), dtype)
        } else {
            let iri = expand_iri(&query);
            let dtype = if is_valid_http_url(&value) {
                format!("{XSD_NS}anyURI")
            } else {
                format!("{XSD_NS}string")
            };
            (iri.clone(), short_iri_name(&iri), dtype)
        };

        let change_key = format!("add::{}::{}", predicate_iri, Uuid::new_v4());
        if let Some(n) = self.nodes.get_mut(&uri) {
            n.staged_changes.insert(
                change_key,
                StagedChange {
                    op: StagedOp::Add,
                    parent_iri: uri.clone(),
                    predicate_iri,
                    label: label.clone(),
                    datatype_iri,
                    old_value: String::new(),
                    new_value: value,
                    embedded_class: None,
                },
            );
        }

        // Clear value & property selection so user can immediately add another or click Commit
        self.card_editor.selected_prop_iri = None;
        self.card_editor.selected_prop_label.clear();
        self.card_editor.selected_prop_range_hint = None;
        self.card_editor
            .add_prop_query
            .update(cx, |inp, cx| inp.set_value("", cx));
        self.card_editor
            .add_prop_value
            .update(cx, |inp, cx| inp.set_value("", cx));
        self.show_toast(format!("Staged +{label} (click Commit PATCH to apply)"), false, cx);
        cx.notify();
    }

    pub fn start_edit_row(
        &mut self,
        uri: String,
        row_id: String,
        current_val: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.card_editor.adding_on_card = None;
        self.card_editor.editing_row = Some((uri.clone(), row_id));
        self.card_editor
            .edit_row_value
            .update(cx, |inp, cx| inp.set_value(current_val, cx));
        let fh = self.card_editor.edit_row_value.read(cx).focus_handle.clone();
        window.focus(&fh, cx);
        self.bring_node_to_front(&uri);
        cx.notify();
    }

    pub fn stage_edit_row(&mut self, uri: String, row: &PropertyRow, cx: &mut Context<Self>) {
        let new_val = self
            .card_editor
            .edit_row_value
            .read(cx)
            .text()
            .trim()
            .to_string();
        if let Some(n) = self.nodes.get_mut(&uri) {
            if new_val == row.value {
                n.staged_changes.remove(&row.id);
            } else if new_val.is_empty() {
                n.staged_changes.insert(
                    row.id.clone(),
                    StagedChange {
                        op: StagedOp::Delete,
                        parent_iri: row.parent_iri.clone(),
                        predicate_iri: row.predicate_iri.clone(),
                        label: row.label.clone(),
                        datatype_iri: row.datatype_iri.clone(),
                        old_value: row.value.clone(),
                        new_value: String::new(),
                        embedded_class: None,
                    },
                );
            } else {
                n.staged_changes.insert(
                    row.id.clone(),
                    StagedChange {
                        op: StagedOp::Change,
                        parent_iri: row.parent_iri.clone(),
                        predicate_iri: row.predicate_iri.clone(),
                        label: row.label.clone(),
                        datatype_iri: row.datatype_iri.clone(),
                        old_value: row.value.clone(),
                        new_value: new_val,
                        embedded_class: None,
                    },
                );
            }
        }
        self.card_editor.editing_row = None;
        cx.notify();
    }

    pub fn stage_delete_row(&mut self, uri: &str, row: &PropertyRow, cx: &mut Context<Self>) {
        if let Some(n) = self.nodes.get_mut(uri) {
            n.staged_changes.insert(
                row.id.clone(),
                StagedChange {
                    op: StagedOp::Delete,
                    parent_iri: row.parent_iri.clone(),
                    predicate_iri: row.predicate_iri.clone(),
                    label: row.label.clone(),
                    datatype_iri: row.datatype_iri.clone(),
                    old_value: row.value.clone(),
                    new_value: String::new(),
                    embedded_class: None,
                },
            );
        }
        if self
            .card_editor
            .editing_row
            .as_ref()
            .map(|(u, r)| u == uri && r == &row.id)
            .unwrap_or(false)
        {
            self.card_editor.editing_row = None;
        }
        cx.notify();
    }

    pub fn undo_staged_change(&mut self, uri: &str, key: &str, cx: &mut Context<Self>) {
        if let Some(n) = self.nodes.get_mut(uri) {
            n.staged_changes.remove(key);
        }
        cx.notify();
    }

    pub fn rebuild_ontology(&mut self, cx: &mut Context<Self>) {
        self.ontology = OntologyRegistry::compose(
            &self.config.enabled_ontology_versions,
            &self.config.custom_ontologies,
        );
        // Re-flatten open cards against the newly composed ontology!
        for (uri, node) in self.nodes.iter_mut() {
            if let Some(ref resp) = node.response {
                let (rows, links) = flatten_properties(&resp.body, uri, &self.ontology);
                node.rows = rows;
                node.links = links;
            }
        }
        self.persist_config();
        cx.notify();
    }

    pub fn toggle_ontology_version(&mut self, ver: OntologyVersion, cx: &mut Context<Self>) {
        if let Some(pos) = self
            .config
            .enabled_ontology_versions
            .iter()
            .position(|v| *v == ver)
        {
            if self.config.enabled_ontology_versions.len() > 1 {
                self.config.enabled_ontology_versions.remove(pos);
            } else {
                self.show_toast("At least one ONE Record ontology version must remain active", true, cx);
                return;
            }
        } else {
            self.config.enabled_ontology_versions.push(ver);
        }
        self.rebuild_ontology(cx);
    }

    pub fn add_custom_ontology(&mut self, cx: &mut Context<Self>) {
        let name = self.server_form.custom_ont_name.read(cx).text().trim().to_string();
        let prefix = self.server_form.custom_ont_prefix.read(cx).text().trim().to_string();
        let ttl = self.server_form.custom_ont_ttl.read(cx).text().trim().to_string();
        if name.is_empty() || ttl.is_empty() {
            self.show_toast("Extension Name and Turtle (.ttl) content are required", true, cx);
            return;
        }
        if let Err(e) = OntologyRegistry::parse_turtle_str(&name, &prefix, &ttl) {
            self.show_toast(format!("Invalid Turtle ontology: {e}"), true, cx);
            return;
        }
        self.config.custom_ontologies.push(CustomOntologySource {
            id: Uuid::new_v4(),
            name: name.clone(),
            namespace_prefix: if prefix.is_empty() { "ext".into() } else { prefix },
            source_url: None,
            ttl_content: ttl,
            enabled: true,
        });
        self.server_form.custom_ont_name.update(cx, |i, cx| i.set_value("", cx));
        self.server_form.custom_ont_prefix.update(cx, |i, cx| i.set_value("", cx));
        self.server_form.custom_ont_ttl.update(cx, |i, cx| i.set_value("", cx));
        self.rebuild_ontology(cx);
        self.show_toast(format!("Added custom ontology '{name}'"), false, cx);
    }

    pub fn toggle_custom_ontology(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if let Some(c) = self.config.custom_ontologies.iter_mut().find(|c| c.id == id) {
            c.enabled = !c.enabled;
        }
        self.rebuild_ontology(cx);
    }

    pub fn delete_custom_ontology(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.config.custom_ontologies.retain(|c| c.id != id);
        self.rebuild_ontology(cx);
        self.show_toast("Custom ontology removed", false, cx);
    }

    pub fn toggle_live_watch(&mut self, cx: &mut Context<Self>) {
        self.hub.live_watch_enabled = !self.hub.live_watch_enabled;
        self.watch_anim_seq = self.watch_anim_seq.wrapping_add(1);
        self.live_watch_gen = self.live_watch_gen.wrapping_add(1);
        let my_gen = self.live_watch_gen;
        if self.hub.live_watch_enabled {
            self.show_toast("Live Watch enabled — polling open objects for changes", false, cx);
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(8))
                        .await;
                    let keep_going = this
                        .update(cx, |app, cx| {
                            if !app.hub.live_watch_enabled || app.live_watch_gen != my_gen {
                                return false;
                            }
                            let uris: Vec<String> = app.nodes.keys().cloned().collect();
                            for u in uris {
                                app.fetch_lo_with_source(u, None, HistorySource::LiveWatch, cx);
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        break;
                    }
                }
            })
            .detach();
        } else {
            self.show_toast("Live Watch paused", false, cx);
        }
        cx.notify();
    }

    pub fn fetch_lo(&mut self, uri: String, at_timestamp: Option<String>, cx: &mut Context<Self>) {
        self.fetch_lo_inner(uri, at_timestamp, HistorySource::ManualReload, false, cx);
    }

    pub fn fetch_lo_with_source(
        &mut self,
        uri: String,
        at_timestamp: Option<String>,
        source: HistorySource,
        cx: &mut Context<Self>,
    ) {
        self.fetch_lo_inner(uri, at_timestamp, source, false, cx);
    }

    fn fetch_lo_inner(
        &mut self,
        uri: String,
        at_timestamp: Option<String>,
        source: HistorySource,
        prune_on_404: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(node) = self.nodes.get_mut(&uri) {
            node.loading = true;
            node.error = None;
        }
        cx.notify();

        let client = self.client.clone();
        let uri_clone = uri.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                client
                    .get_logistics_object(&uri_clone, false, at_timestamp.as_deref())
                    .await
            })
            .await;

            let _ = this.update(cx, |app, cx| {
                let mut new_history_entry = None;
                let mut pruned_missing = false;
                let mut fetch_err_toast: Option<String> = None;

                if let Some(node) = app.nodes.get_mut(&uri) {
                    node.loading = false;
                    match res {
                        Ok(resp) => {
                            let (rows, links) = flatten_properties(&resp.body, &uri, &app.ontology);
                            let prev_rev = node.response.as_ref().and_then(|r| r.revision);
                            let diffs = if !node.rows.is_empty() {
                                diff_property_rows(&node.rows, &rows)
                            } else {
                                Vec::new()
                            };

                            // Record snapshot if first load or revision/fields changed
                            if node.snapshots.is_empty() || !diffs.is_empty() || prev_rev != resp.revision {
                                node.snapshots.insert(
                                    0,
                                    LoSnapshot {
                                        captured_at: Utc::now(),
                                        revision: resp.revision,
                                        rows: rows.clone(),
                                        body: resp.body.clone(),
                                    },
                                );
                                node.snapshots.truncate(25);
                            }

                            if !diffs.is_empty() {
                                node.last_diffs = diffs.clone();
                                new_history_entry = Some(ChangeHistoryEntry {
                                    id: Uuid::new_v4(),
                                    timestamp: Utc::now(),
                                    lo_uri: uri.clone(),
                                    lo_type: resp
                                        .type_iri
                                        .as_deref()
                                        .and_then(|t| t.rsplit_once('#').map(|(_, s)| s))
                                        .unwrap_or("LogisticsObject")
                                        .to_string(),
                                    from_revision: prev_rev,
                                    to_revision: resp.revision,
                                    source,
                                    actor: None,
                                    diffs,
                                });
                            }

                            if let Some(rev) = resp.revision {
                                node.selected_revision_input = rev.to_string();
                            }
                            node.rows = rows;
                            node.links = links;
                            node.response = Some(resp);
                            node.error = None;
                            node.refresh_cached_display();
                        }
                        Err(e) => {
                            let is_404 = matches!(
                                &e,
                                neoneplay_core::ClientError::Api(api_err)
                                    if api_err.status_code == 404
                            );
                            if prune_on_404 && is_404 && node.response.is_none() {
                                pruned_missing = true;
                            } else {
                                node.error = Some(e.to_string());
                                if source == HistorySource::ManualReload {
                                    fetch_err_toast = Some(format!(
                                        "Failed to load '{}': {e}",
                                        short_uri_tail(&uri)
                                    ));
                                }
                            }
                        }
                    }
                }
                if pruned_missing {
                    app.remove_node_inner(&uri, cx);
                    app.show_toast(
                        format!(
                            "Removed missing object '{}' from saved canvas (404 Not Found)",
                            short_uri_tail(&uri)
                        ),
                        false,
                        cx,
                    );
                    return;
                }
                app.linked_search_cache.remove(&uri);
                app.linked_search_crawled_depth = 0;
                app.invalidate_card_height(&uri);
                if app
                    .pending_search_focus
                    .as_ref()
                    .is_some_and(|p| p.uri == uri)
                {
                    if let Some(pending) = app.pending_search_focus.take() {
                        let resolved_row = app
                            .nodes
                            .get(&uri)
                            .and_then(|n| {
                                let org = app
                                    .find_server_for_uri(&uri)
                                    .map(|s| s.org_name.as_str())
                                    .unwrap_or(n.host_fallback_cached.as_str());
                                match_loaded_node_full_text(n, org, &pending.query)
                                    .and_then(|hit| hit.matched_row_id)
                            })
                            .or(pending.matched_row_id);
                        let vp_size = app.last_viewport_size.get();
                        app.focus_node_in_viewport(&uri, resolved_row, vp_size, cx);
                    }
                }
                if let Some(err_msg) = fetch_err_toast {
                    app.show_toast(err_msg, true, cx);
                }
                if let Some(entry) = new_history_entry {
                    let count = entry.diffs.len();
                    let lo_type = entry.lo_type.clone();
                    app.hub.history_feed.insert(0, entry);
                    app.hub.history_feed.truncate(100);
                    app.show_toast(
                        format!("Detected {count} change(s) on {lo_type}"),
                        false,
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn insert_edge_dedup(
        &mut self,
        source_uri: &str,
        target_uri: String,
        label: String,
        predicate_iri: Option<String>,
    ) {
        if !self.nodes.contains_key(source_uri) || !self.nodes.contains_key(&target_uri) {
            return;
        }
        let exists = self.edges.iter().any(|e| {
            if e.source != source_uri || e.target != target_uri {
                return false;
            }
            match (&e.predicate_iri, &predicate_iri) {
                (Some(a), Some(b)) => a == b,
                _ => e.label.as_deref() == Some(label.as_str()),
            }
        });
        if !exists {
            let pred_key = predicate_iri.as_deref().unwrap_or(label.as_str());
            let edge_id = format!("{source_uri}::{pred_key}->{target_uri}");
            self.edges.push(CanvasEdge {
                id: edge_id,
                source: source_uri.to_string(),
                target: target_uri,
                label: Some(label),
                predicate_iri,
            });
        }
    }

    pub fn spawn_linked_objects(&mut self, source_uri: &str, cx: &mut Context<Self>) {
        let Some(node) = self.nodes.get(source_uri) else {
            return;
        };
        let origin = node.position;
        let links = node.links.clone();
        if links.is_empty() {
            return;
        }
        self.record_undo_snapshot(format!("Open {} linked card(s)", links.len()));
        let count = links.len() as f32;
        let offset = -0.5 * (count - 1.0) * 260.0;

        for (idx, link) in links.into_iter().enumerate() {
            let gap_x = required_edge_gap_x(&link.label);
            let target_pos = CanvasPoint {
                x: origin.x + CARD_WIDTH + gap_x,
                y: origin.y + offset + (idx as f32) * 260.0,
            };
            if !self.nodes.contains_key(&link.target_uri) {
                self.add_and_fetch_lo(link.target_uri.clone(), target_pos, cx);
            }
            self.insert_edge_dedup(
                source_uri,
                link.target_uri,
                link.label,
                Some(link.predicate_iri),
            );
        }
        self.persist_config();
        cx.notify();
    }

    pub fn spawn_single_link(
        &mut self,
        source_uri: &str,
        target_uri: String,
        label: String,
        predicate_iri: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.record_undo_snapshot(format!("Open linked '{}'", short_uri_tail(&target_uri)));
        self.spawn_single_link_inner(source_uri, target_uri, label, predicate_iri, cx);
    }

    fn spawn_single_link_inner(
        &mut self,
        source_uri: &str,
        target_uri: String,
        label: String,
        predicate_iri: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(origin) = self.nodes.get(source_uri).map(|n| n.position) else {
            return;
        };
        let gap_x = required_edge_gap_x(&label);
        if !self.nodes.contains_key(&target_uri) {
            self.add_and_fetch_lo(
                target_uri.clone(),
                CanvasPoint {
                    x: origin.x + CARD_WIDTH + gap_x,
                    y: origin.y,
                },
                cx,
            );
        }
        self.insert_edge_dedup(source_uri, target_uri, label, predicate_iri);
        self.persist_config();
        cx.notify();
    }

    pub fn remove_node(&mut self, uri: &str, cx: &mut Context<Self>) {
        if self.nodes.contains_key(uri) {
            self.record_undo_snapshot(format!("Remove '{}'", short_uri_tail(uri)));
        }
        self.remove_node_inner(uri, cx);
    }

    /// Remove all currently selected cards (or the active focused card) from the canvas in one undoable step.
    pub fn remove_selected_nodes(&mut self, cx: &mut Context<Self>) -> bool {
        let mut targets: Vec<String> = self
            .hub
            .selected_nodes
            .iter()
            .filter(|u| self.nodes.contains_key(*u))
            .cloned()
            .collect();
        if targets.is_empty()
            && let Some(ref focused) = self.hub.selected_lo_uri
            && self.nodes.contains_key(focused)
        {
            targets.push(focused.clone());
        }
        if targets.is_empty() {
            return false;
        }
        targets.sort();
        let desc = if targets.len() == 1 {
            format!("Remove '{}'", short_uri_tail(&targets[0]))
        } else {
            format!("Remove {} cards", targets.len())
        };
        self.record_undo_snapshot(desc);
        let count = targets.len();
        let single_name = if count == 1 {
            Some(short_uri_tail(&targets[0]))
        } else {
            None
        };
        for uri in targets {
            self.nodes.remove(&uri);
            self.edges.retain(|e| e.source != uri && e.target != uri);
            self.hub.selected_nodes.remove(&uri);
            self.measured_card_heights.borrow_mut().remove(&uri);
            if self.card_editor.adding_on_card.as_deref() == Some(uri.as_str()) {
                self.card_editor.adding_on_card = None;
            }
            if self
                .card_editor
                .editing_row
                .as_ref()
                .map(|(u, _)| u.as_str())
                == Some(uri.as_str())
            {
                self.card_editor.editing_row = None;
            }
            if self.hub.selected_lo_uri.as_deref() == Some(uri.as_str()) {
                self.hub.selected_lo_uri = None;
            }
        }
        self.linked_search_crawled_depth = 0;
        self.persist_config();
        let toast = if let Some(name) = single_name {
            format!("Removed '{name}' from canvas")
        } else {
            format!("Removed {count} cards from canvas")
        };
        self.show_toast(toast, false, cx);
        cx.notify();
        true
    }

    fn remove_node_inner(&mut self, uri: &str, cx: &mut Context<Self>) {
        self.nodes.remove(uri);
        self.edges.retain(|e| e.source != uri && e.target != uri);
        self.hub.selected_nodes.remove(uri);
        self.measured_card_heights.borrow_mut().remove(uri);
        if self.card_editor.adding_on_card.as_deref() == Some(uri) {
            self.card_editor.adding_on_card = None;
        }
        if self
            .card_editor
            .editing_row
            .as_ref()
            .map(|(u, _)| u.as_str())
            == Some(uri)
        {
            self.card_editor.editing_row = None;
        }
        self.persist_config();
        cx.notify();
    }

    pub fn commit_staged_changes(&mut self, uri: String, cx: &mut Context<Self>) {
        let Some(node) = self.nodes.get(&uri) else {
            return;
        };
        if node.staged_changes.is_empty() {
            if let Some(n) = self.nodes.get_mut(&uri) {
                n.in_edit = false;
            }
            cx.notify();
            return;
        }

        let rev = node
            .response
            .as_ref()
            .and_then(|r| r.latest_revision)
            .unwrap_or(1);
        let changes: Vec<_> = node.staged_changes.values().cloned().collect();
        let payload = build_change_payload(
            &uri,
            rev,
            None,
            false,
            &changes,
            &self.ontology,
        );
        let auto_accept = self
            .find_server_for_uri(&uri)
            .map(|s| s.auto_accept_own_requests)
            .unwrap_or(false);

        let client = self.client.clone();
        let uri_clone = uri.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                let change_req_uri = client.patch_logistics_object(&uri_clone, &payload).await?;
                if auto_accept {
                    let _ = client
                        .update_action_request_status(&change_req_uri, RequestStatus::RequestAccepted)
                        .await;
                }
                Ok::<String, neoneplay_core::ClientError>(change_req_uri)
            })
            .await;

            let _ = this.update(cx, |app, cx| match res {
                Ok(ar_uri) => {
                    if let Some(n) = app.nodes.get_mut(&uri) {
                        n.in_edit = false;
                        n.staged_changes.clear();
                    }
                    if app.card_editor.adding_on_card.as_deref() == Some(uri.as_str()) {
                        app.card_editor.adding_on_card = None;
                    }
                    if app
                        .card_editor
                        .editing_row
                        .as_ref()
                        .map(|(u, _)| u.as_str())
                        == Some(uri.as_str())
                    {
                        app.card_editor.editing_row = None;
                    }
                    app.show_toast(
                        if auto_accept {
                            format!("ChangeRequest accepted: {ar_uri}")
                        } else {
                            format!("ChangeRequest submitted: {ar_uri} (manage in 1R Hub)")
                        },
                        false,
                        cx,
                    );
                    app.inspect_action_request(ar_uri, cx);
                    app.fetch_lo(uri, None, cx);
                }
                Err(e) => app.show_toast(format!("PATCH failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn load_events_for_lo(&mut self, lo_uri: String, cx: &mut Context<Self>) {
        self.hub.selected_lo_uri = Some(lo_uri.clone());
        self.hub.events_loading = true;
        self.open_menu(MenuTab::Events, cx);

        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move { client.get_logistics_events(&lo_uri).await }).await;
            let _ = this.update(cx, |app, cx| {
                app.hub.events_loading = false;
                match res {
                    Ok(evts) => app.hub.events = evts,
                    Err(e) => app.show_toast(format!("Failed loading events: {e}"), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn submit_logistics_event(&mut self, lo_uris: Vec<String>, cx: &mut Context<Self>) {
        if lo_uris.is_empty() {
            self.show_toast("Select at least one Logistics Object first", true, cx);
            return;
        }
        let input = CreateLogisticsEventInput {
            is_status_update_event: self.modal_forms.event_is_status_update,
            event_name: self.modal_forms.event_name.read(cx).text().to_string(),
            event_code: self.modal_forms.event_code.read(cx).text().to_string(),
            event_date: Utc::now(),
            event_time_type: self.modal_forms.event_time_type.clone(),
            recording_organization_uri: {
                let s = self.modal_forms.event_org_uri.read(cx).text().trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            },
            recorded_piece_count: self
                .modal_forms
                .event_piece_count
                .read(cx)
                .text()
                .trim()
                .parse::<i64>()
                .ok(),
            transport_movement_ref: {
                let s = self.modal_forms.event_tm_ref.read(cx).text().trim().to_string();
                if s.is_empty() { None } else { Some(s) }
            },
        };

        let client = self.client.clone();
        let first_uri = lo_uris[0].clone();
        let base_url = self
            .find_server_for_uri(&first_uri)
            .map(|s| s.base_url.clone())
            .unwrap_or_else(|| {
                first_uri
                    .split("/logistics-objects")
                    .next()
                    .unwrap_or(&first_uri)
                    .to_string()
            });

        cx.spawn(async move |this, cx| {
            let is_bulk = lo_uris.len() > 1;
            let res = runtime::spawn_io(async move {
                if is_bulk {
                    client
                        .create_bulk_logistics_events(&base_url, &lo_uris, &input)
                        .await
                        .map(|_| format!("Bulk event created for {} objects", lo_uris.len()))
                } else {
                    client
                        .create_logistics_event(&first_uri, &input)
                        .await
                        .map(|loc| format!("Event created: {loc}"))
                }
            })
            .await;

            let _ = this.update(cx, |app, cx| match res {
                Ok(msg) => {
                    app.show_toast(msg, false, cx);
                    if app.active_menu == Some(MenuTab::Events) {
                        if let Some(u) = app.hub.selected_lo_uri.clone() {
                            app.load_events_for_lo(u, cx);
                        }
                    }
                }
                Err(e) => app.show_toast(format!("Event creation failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn load_audit_trail(&mut self, lo_uri: String, cx: &mut Context<Self>) {
        self.hub.selected_lo_uri = Some(lo_uri.clone());
        self.hub.audit_loading = true;
        cx.notify();

        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                client.get_audit_trail(&lo_uri, None, None, None).await
            })
            .await;
            let _ = this.update(cx, |app, cx| {
                app.hub.audit_loading = false;
                match res {
                    Ok(trail) => {
                        for ar in &trail.action_requests {
                            if !app.hub.action_requests.iter().any(|x| x.uri == ar.uri) {
                                app.hub.action_requests.push(ar.clone());
                            }
                        }
                        app.hub.audit_trail = Some(trail);
                    }
                    Err(e) => app.show_toast(format!("Audit trail failed: {e}"), true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn inspect_action_request(&mut self, ar_uri: String, cx: &mut Context<Self>) {
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move { client.get_action_request(&ar_uri).await }).await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(summary) => {
                    app.hub.action_requests.retain(|x| x.uri != summary.uri);
                    app.hub.action_requests.insert(0, summary);
                    cx.notify();
                }
                Err(e) => app.show_toast(format!("ActionRequest fetch failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn decide_action_request(
        &mut self,
        ar_uri: String,
        status: Option<RequestStatus>,
        cx: &mut Context<Self>,
    ) {
        let client = self.client.clone();
        let ar_clone = ar_uri.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                match status {
                    Some(st) => client.update_action_request_status(&ar_clone, st).await,
                    None => client.revoke_action_request(&ar_clone).await,
                }
            })
            .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(()) => {
                    app.show_toast("ActionRequest updated", false, cx);
                    app.inspect_action_request(ar_uri, cx);
                }
                Err(e) => app.show_toast(format!("ActionRequest update failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn save_server_from_form(&mut self, cx: &mut Context<Self>) {
        let org_name = self.server_form.org_name.read(cx).text().trim().to_string();
        let base_url = self
            .server_form
            .base_url
            .read(cx)
            .text()
            .trim()
            .trim_end_matches('/')
            .to_string();
        if org_name.is_empty() || base_url.is_empty() {
            self.show_toast("Organization Name and Base URL are required", true, cx);
            return;
        }

        // Save global proxy URL too
        let proxy_text = self.server_form.proxy_url_input.read(cx).text().trim().to_string();
        self.config.proxy_url = if proxy_text.is_empty() {
            None
        } else {
            Some(proxy_text.clone())
        };
        self.client
            .token_manager()
            .set_proxy_url(self.config.proxy_url.clone());

        let auth_method = match self.server_form.auth_kind {
            ServerAuthKind::None => AuthMethod::None,
            ServerAuthKind::StaticBearer => AuthMethod::StaticBearer,
            ServerAuthKind::ClientCredentials => AuthMethod::OAuth2ClientCredentials {
                token_url: self.server_form.token_url.read(cx).text().trim().to_string(),
                client_id: self.server_form.client_id.read(cx).text().trim().to_string(),
                scope: self.server_form.scopes.read(cx).text().trim().to_string(),
                audience: None,
            },
            ServerAuthKind::OidcPkceSso => AuthMethod::OidcPkce {
                issuer_url: self.server_form.issuer_url.read(cx).text().trim().to_string(),
                authorization_url: None,
                token_url: {
                    let t = self.server_form.token_url.read(cx).text().trim().to_string();
                    if t.is_empty() { None } else { Some(t) }
                },
                client_id: self.server_form.client_id.read(cx).text().trim().to_string(),
                scopes: self.server_form.scopes.read(cx).text().trim().to_string(),
                idp_hint: {
                    let h = self.server_form.idp_hint.read(cx).text().trim().to_string();
                    if h.is_empty() { None } else { Some(h) }
                },
                redirect_uri: None,
            },
        };

        let id = self.server_form.editing_id.unwrap_or_else(Uuid::new_v4);
        let server = ServerConfig {
            id,
            org_name: org_name.clone(),
            base_url,
            color: self.server_form.color.clone(),
            auth_method,
            use_proxy: self.server_form.use_proxy,
            auto_accept_own_requests: self.server_form.auto_accept,
            server_info: self
                .config
                .servers
                .iter()
                .find(|s| s.id == id)
                .and_then(|s| s.server_info.clone()),
        };

        // Persist secrets separately
        let mut creds = self.client.token_manager().get_credentials(id);
        let static_tok = self.server_form.static_token.read(cx).text().trim().to_string();
        if !static_tok.is_empty() {
            creds.static_token = Some(static_tok);
        }
        let client_sec = self.server_form.client_secret.read(cx).text().trim().to_string();
        if !client_sec.is_empty() {
            creds.client_secret = Some(client_sec);
        }
        let bundle = SecretBundle::from(&creds);
        let _ = neoneplay_storage::save_secret(id, &bundle);
        self.client.token_manager().set_credentials(id, creds);
        self.client.token_manager().upsert_server(server.clone());

        if let Some(existing) = self.config.servers.iter_mut().find(|s| s.id == id) {
            *existing = server;
        } else {
            self.config.servers.push(server);
        }
        if self.modal_forms.create_lo_server_id.is_none() {
            self.modal_forms.create_lo_server_id = Some(id);
        }

        self.server_form.editing_id = None;
        self.persist_config();
        self.show_toast(format!("Saved server '{org_name}'"), false, cx);
        cx.notify();
    }

    pub fn delete_server(&mut self, server_id: Uuid, cx: &mut Context<Self>) {
        self.config.servers.retain(|s| s.id != server_id);
        self.client.token_manager().remove_server(server_id);
        neoneplay_storage::delete_secret(server_id);
        self.persist_config();
        self.show_toast("Server removed", false, cx);
        cx.notify();
    }

    pub fn discover_server(&mut self, server_id: Uuid, cx: &mut Context<Self>) {
        let Some(srv) = self.config.servers.iter().find(|s| s.id == server_id).cloned() else {
            return;
        };
        let client = self.client.clone();
        let base_url = srv.base_url.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move { client.discover_server_info(&base_url).await }).await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(info) => {
                    let vers = info.supported_api_versions.join(", ");
                    if let Some(s) = app.config.servers.iter_mut().find(|s| s.id == server_id) {
                        s.server_info = Some(info);
                        app.client.token_manager().upsert_server(s.clone());
                    }
                    app.persist_config();
                    app.show_toast(format!("Connected! API versions: {vers}"), false, cx);
                }
                Err(e) => app.show_toast(format!("Discovery failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn trigger_sso_login(&mut self, server_id: Uuid, cx: &mut Context<Self>) {
        let Some(srv) = self.config.servers.iter().find(|s| s.id == server_id).cloned() else {
            return;
        };
        #[cfg(not(target_family = "wasm"))]
        {
            let tm = self.client.token_manager().clone();
            let method = srv.auth_method.clone();
            let use_proxy = srv.use_proxy;
            self.show_toast("Opening browser for OIDC / SAML SSO login...", false, cx);
            cx.spawn(async move |this, cx| {
                let res = runtime::spawn_io(async move {
                    tm.interactive_oidc_login_native(server_id, &method, use_proxy)
                        .await
                })
                .await;
                let _ = this.update(cx, |app, cx| match res {
                    Ok(_state) => {
                        let creds = app.client.token_manager().get_credentials(server_id);
                        let _ = neoneplay_storage::save_secret(server_id, &SecretBundle::from(&creds));
                        app.show_toast("SSO login succeeded! Token cached & auto-renewal active.", false, cx);
                    }
                    Err(e) => app.show_toast(format!("SSO login failed: {e}"), true, cx),
                });
            })
            .detach();
        }
        #[cfg(target_family = "wasm")]
        {
            let tm = self.client.token_manager().clone();
            let method = srv.auth_method.clone();
            let use_proxy = srv.use_proxy;
            let redirect_uri = web_sys::window()
                .and_then(|w| w.location().href().ok())
                .unwrap_or_default();
            cx.spawn(async move |this, cx| {
                let res = runtime::spawn_io(async move {
                    tm.build_oidc_authorize_url(&method, &redirect_uri, use_proxy)
                        .await
                })
                .await;
                let _ = this.update(cx, |app, cx| match res {
                    Ok((url, _pkce, _token_ep)) => {
                        if let Some(w) = web_sys::window() {
                            let _ = w.open_with_url(url.as_str());
                        }
                        app.show_toast("Opened OIDC/SAML login tab", false, cx);
                    }
                    Err(e) => app.show_toast(format!("OIDC init failed: {e}"), true, cx),
                });
            })
            .detach();
        }
    }

    pub fn submit_create_lo(&mut self, cx: &mut Context<Self>) {
        let Some(server_id) = self.modal_forms.create_lo_server_id else {
            self.show_toast("Please add and select a server first", true, cx);
            return;
        };
        let Some(srv) = self.config.servers.iter().find(|s| s.id == server_id).cloned() else {
            return;
        };
        let class_name = self.modal_forms.create_lo_class.clone();
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                client
                    .create_logistics_object(&srv.base_url, &class_name, None)
                    .await
            })
            .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(uri) => {
                    app.active_menu = None;
                    app.record_undo_snapshot(format!("Create '{}'", short_uri_tail(&uri)));
                    app.show_toast(format!("Created {uri}"), false, cx);
                    let pos = CanvasPoint {
                        x: 160.0 + (app.nodes.len() as f32) * 40.0,
                        y: 140.0 + (app.nodes.len() as f32) * 30.0,
                    };
                    app.add_and_fetch_lo(uri, pos, cx);
                }
                Err(e) => app.show_toast(format!("Create LO failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn submit_subscription(&mut self, cx: &mut Context<Self>) {
        let topic = self.modal_forms.sub_topic.read(cx).text().trim().to_string();
        let subscriber = self
            .modal_forms
            .sub_subscriber_uri
            .read(cx)
            .text()
            .trim()
            .to_string();
        let Some(srv) = self.config.servers.first().cloned() else {
            self.show_toast("Configure a server first", true, cx);
            return;
        };
        let input = CreateSubscriptionInput {
            subscriber_uri: subscriber,
            topic_type: self.modal_forms.sub_topic_type.clone(),
            topic,
            description: Some("Created via NE:ONE Play".into()),
            include_subscription_event_types: vec![
                "LOGISTICS_OBJECT_UPDATED".into(),
                "LOGISTICS_EVENT_RECEIVED".into(),
            ],
            send_logistics_object_body: true,
            notify_request_status_change: true,
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                client.create_subscription(&srv.base_url, &input).await
            })
            .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(loc) => {
                    app.show_toast(format!("SubscriptionRequest created: {loc}"), false, cx);
                    app.inspect_action_request(loc, cx);
                }
                Err(e) => app.show_toast(format!("Subscription failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn submit_access_delegation(&mut self, cx: &mut Context<Self>) {
        let lo_uri = self.modal_forms.del_lo_uri.read(cx).text().trim().to_string();
        let partner = self.modal_forms.del_partner_uri.read(cx).text().trim().to_string();
        let desc = self.modal_forms.del_desc.read(cx).text().trim().to_string();
        let Some(srv) = self
            .find_server_for_uri(&lo_uri)
            .or_else(|| self.config.servers.first())
            .cloned()
        else {
            self.show_toast("Configure a server first", true, cx);
            return;
        };
        let input = CreateAccessDelegationInput {
            logistics_object_uris: vec![lo_uri],
            is_requested_for_uri: partner,
            permissions: vec![
                "GET_LOGISTICS_OBJECT".into(),
                "GET_LOGISTICS_EVENT".into(),
                "PATCH_LOGISTICS_OBJECT".into(),
                "POST_LOGISTICS_EVENT".into(),
            ],
            description: if desc.is_empty() { None } else { Some(desc) },
            notify_request_status_change: true,
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                client.create_access_delegation(&srv.base_url, &input).await
            })
            .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(loc) => {
                    app.hub.last_delegation_uri = Some(loc.clone());
                    app.show_toast(format!("AccessDelegation created: {loc}"), false, cx);
                    app.inspect_action_request(loc, cx);
                }
                Err(e) => app.show_toast(format!("AccessDelegation failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn submit_verification(&mut self, cx: &mut Context<Self>) {
        let lo_uri = self.modal_forms.ver_lo_uri.read(cx).text().trim().to_string();
        let desc = self.modal_forms.ver_desc.read(cx).text().trim().to_string();
        let rev = self
            .nodes
            .get(&lo_uri)
            .and_then(|n| n.response.as_ref())
            .and_then(|r| r.latest_revision)
            .unwrap_or(1);
        let Some(srv) = self
            .find_server_for_uri(&lo_uri)
            .or_else(|| self.config.servers.first())
            .cloned()
        else {
            self.show_toast("Configure a server first", true, cx);
            return;
        };
        let input = CreateVerificationInput {
            logistics_object_uri: lo_uri,
            revision: rev,
            description: if desc.is_empty() { None } else { Some(desc) },
            notify_request_status_change: true,
        };
        let client = self.client.clone();
        cx.spawn(async move |this, cx| {
            let res = runtime::spawn_io(async move {
                client
                    .create_verification_request(&srv.base_url, &input)
                    .await
            })
            .await;
            let _ = this.update(cx, |app, cx| match res {
                Ok(loc) => {
                    app.hub.last_verification_uri = Some(loc.clone());
                    app.show_toast(format!("VerificationRequest created: {loc}"), false, cx);
                    app.inspect_action_request(loc, cx);
                }
                Err(e) => app.show_toast(format!("Verification failed: {e}"), true, cx),
            });
        })
        .detach();
    }

    pub fn clear_canvas(&mut self, cx: &mut Context<Self>) {
        if !self.nodes.is_empty() {
            self.record_undo_snapshot(format!("Clear {} card(s)", self.nodes.len()));
        }
        self.nodes.clear();
        self.edges.clear();
        self.measured_card_heights.borrow_mut().clear();
        self.hub.selected_nodes.clear();
        self.hub.selected_lo_uri = None;
        self.card_editor.adding_on_card = None;
        self.card_editor.editing_row = None;
        self.linked_search_cache.clear();
        self.linked_search_crawled_depth = 0;
        self.linked_search_in_flight = false;
        self.linked_search_gen = self.linked_search_gen.wrapping_add(1);
        self.persist_config();
        self.show_toast("Canvas cleared", false, cx);
        cx.notify();
    }

    /// Expand every card currently on the canvas to `ExpansionState::Expanded`.
    pub fn expand_all_cards_full(&mut self, cx: &mut Context<Self>) {
        if self.nodes.is_empty() {
            self.show_toast("No cards on canvas to expand", false, cx);
            return;
        }
        if self
            .nodes
            .values()
            .any(|n| n.expansion != ExpansionState::Expanded)
        {
            self.record_undo_snapshot("Expand all cards");
        }
        let mut changed = 0usize;
        let uris: Vec<String> = self.nodes.keys().cloned().collect();
        for uri in &uris {
            if let Some(n) = self.nodes.get_mut(uri)
                && n.expansion != ExpansionState::Expanded
            {
                n.prev_body_height = match n.expansion {
                    ExpansionState::Closed => 0.0,
                    ExpansionState::Folded => 260.0,
                    ExpansionState::Expanded => 440.0,
                };
                n.expansion = ExpansionState::Expanded;
                n.expand_anim_seq = n.expand_anim_seq.wrapping_add(1);
                changed += 1;
            }
            self.invalidate_card_height(uri);
        }
        let total = self.nodes.len();
        if changed > 0 {
            self.show_toast(
                format!("Expanded {changed} card(s) to full detail ({total} total)"),
                false,
                cx,
            );
        } else {
            self.show_toast(format!("All {total} card(s) are already fully expanded"), false, cx);
        }
        cx.notify();
    }

    /// Collapse every card currently on the canvas to `ExpansionState::Closed`.
    pub fn collapse_all_cards(&mut self, cx: &mut Context<Self>) {
        if self.nodes.is_empty() {
            self.show_toast("No cards on canvas to collapse", false, cx);
            return;
        }
        if self
            .nodes
            .values()
            .any(|n| n.expansion != ExpansionState::Closed)
        {
            self.record_undo_snapshot("Collapse all cards");
        }
        let uris: Vec<String> = self.nodes.keys().cloned().collect();
        for uri in &uris {
            if let Some(n) = self.nodes.get_mut(uri)
                && n.expansion != ExpansionState::Closed
            {
                n.prev_body_height = match n.expansion {
                    ExpansionState::Closed => 0.0,
                    ExpansionState::Folded => 260.0,
                    ExpansionState::Expanded => 440.0,
                };
                n.expansion = ExpansionState::Closed;
                n.expand_anim_seq = n.expand_anim_seq.wrapping_add(1);
            }
            self.invalidate_card_height(uri);
        }
        self.card_editor.adding_on_card = None;
        self.card_editor.editing_row = None;
        self.show_toast(format!("Collapsed {} card(s)", self.nodes.len()), false, cx);
        cx.notify();
    }

    /// Fit and center all canvas cards into the current window viewport.
    pub fn fit_canvas_to_viewport(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nodes.is_empty() {
            self.show_toast("No cards on canvas to fit", false, cx);
            return;
        }
        let vp_sz = window.viewport_size();
        let vw: f32 = vp_sz.width.into();
        let vh: f32 = vp_sz.height.into();
        let next_vp = {
            let heights = self.measured_card_heights.borrow();
            fit_viewport_to_nodes(
                &self.nodes,
                &heights,
                self.card_editor.adding_on_card.as_deref(),
                vw,
                vh,
            )
        };
        self.viewport = next_vp;
        self.persist_config();
        cx.notify();
    }

    /// Auto-arrange all cards on the canvas for minimal total edge distance,
    /// minimal edge crossings, and clean non-overlapping spacing, then fit the viewport.
    pub fn auto_layout_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nodes.is_empty() {
            self.show_toast("No cards on canvas to lay out", false, cx);
            return;
        }
        self.record_undo_snapshot("Auto-layout canvas");
        let new_positions = {
            let heights = self.measured_card_heights.borrow();
            compute_optimal_layout(
                &self.nodes,
                &self.edges,
                &heights,
                self.card_editor.adding_on_card.as_deref(),
            )
        };
        for (uri, pos) in new_positions {
            if let Some(node) = self.nodes.get_mut(&uri) {
                node.position = pos;
            }
        }
        self.fit_canvas_to_viewport(window, cx);
        self.show_toast(
            format!("Auto-laid out {} card(s)", self.nodes.len()),
            false,
            cx,
        );
    }

    /// Move the active highlighted option up/down in the search results or slash-command dropdown
    /// and scroll the dropdown list automatically when the selected item leaves the visible area.
    pub fn move_search_selection(&mut self, raw: &str, delta: i32, cx: &mut Context<Self>) -> bool {
        let trimmed = raw.trim();
        let is_cmd = trimmed.starts_with('/');
        let len = if is_cmd {
            matching_slash_commands(trimmed).len()
        } else if !trimmed.is_empty() && !is_valid_http_url(trimmed) {
            self.collect_search_matches(trimmed).len().min(25)
        } else {
            0
        };
        if len == 0 {
            return false;
        }
        self.search_results_dismissed = false;
        let cur = self.search_selected_idx.min(len - 1) as isize;
        let next = (cur + delta as isize).rem_euclid(len as isize) as usize;
        self.search_selected_idx = next;
        if is_cmd {
            self.slash_cmd_scroll_handle.scroll_to_item(next);
        } else {
            self.search_results_scroll_handle.scroll_to_item(next);
        }
        cx.notify();
        true
    }

    /// Focus the top search bar immediately (used by Ctrl+K / Cmd+K) so the user can start typing right away.
    pub fn focus_search_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active_menu = None;
        self.closing_menu = None;
        self.notification_center_open = false;
        self.notification_center_closing = false;
        self.search_results_dismissed = false;
        self.search_selected_idx = 0;
        self.search_results_scroll_handle.scroll_to_item(0);
        self.slash_cmd_scroll_handle.scroll_to_item(0);
        let fh = self.search_input.read(cx).focus_handle.clone();
        fh.focus(window, cx);
        self.search_input
            .update(cx, |inp, cx| inp.select_all_and_notify(cx));
        cx.notify();
    }

    /// Execute a top-bar slash command (e.g. `/expand-full`, `/layout`, `/create`).
    pub fn execute_slash_command(
        &mut self,
        raw: &str,
        clear_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cmd) = resolve_slash_command(raw) else {
            self.show_toast(
                format!(
                    "Unknown command '{}' — try /expand-full, /layout, /collapse, /fit, /create, or /theme {{system, light, dark}}",
                    raw.trim()
                ),
                true,
                cx,
            );
            return;
        };
        if clear_input {
            self.search_input
                .update(cx, |inp, cx| inp.set_value("", cx));
        }
        self.add_node_mode = false;
        self.root_focus_handle.focus(window, cx);
        match cmd {
            SlashCommand::ExpandFull => self.expand_all_cards_full(cx),
            SlashCommand::Layout => self.auto_layout_canvas(window, cx),
            SlashCommand::Collapse => self.collapse_all_cards(cx),
            SlashCommand::Fit => self.fit_canvas_to_viewport(window, cx),
            SlashCommand::Create => {
                if self.active_menu != Some(MenuTab::Create) {
                    self.open_menu(MenuTab::Create, cx);
                }
            }
            SlashCommand::Theme(mode) => {
                self.set_theme_mode(mode, cx);
                let label = match mode {
                    ThemeMode::System => "System",
                    ThemeMode::Light => "Light",
                    ThemeMode::Dark => "Dark",
                };
                self.show_toast(format!("Theme set to {label}"), false, cx);
            }
        }
    }

    pub fn load_canvas_document(&mut self, doc: CanvasDocument, cx: &mut Context<Self>) {
        self.nodes.clear();
        self.measured_card_heights.borrow_mut().clear();
        self.edges.clear();
        self.viewport = sanitize_viewport(doc.viewport);

        let mut id_to_uri: HashMap<String, String> = HashMap::new();
        for node in doc.nodes {
            let uri = if node.data.uri.is_empty() {
                node.id.clone()
            } else {
                node.data.uri.clone()
            };
            id_to_uri.insert(node.id, uri.clone());
            id_to_uri.insert(uri.clone(), uri.clone());

            let z = self.next_z_index;
            self.next_z_index = self.next_z_index.wrapping_add(1);
            let mut state = LoNodeState::new(uri.clone(), node.position);
            state.z_index = z;
            self.nodes.insert(uri.clone(), state);
            self.fetch_lo_inner(uri, None, HistorySource::ManualReload, true, cx);
        }

        for edge in doc.edges {
            let src = id_to_uri
                .get(&edge.source)
                .cloned()
                .unwrap_or(edge.source);
            let dst = id_to_uri
                .get(&edge.target)
                .cloned()
                .unwrap_or(edge.target);
            let label = edge.label.unwrap_or_default();
            self.insert_edge_dedup(&src, dst, label, edge.predicate_iri);
        }
        cx.notify();
    }
    fn render_notification_center(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme();
        let closing = self.notification_center_closing;
        let anim_seq = self.notification_center_anim_seq;
        let count = self.notification_history.len();
        let drawer_anim_id =
            gpui::ElementId::Name(format!("notif-center-drawer-{anim_seq}").into());

        div()
            .id("notification-center-drawer")
            .occlude()
            .absolute()
            .top(px(HEADER_HEIGHT))
            .bottom_0()
            .right_0()
            .w(px(380.0))
            .bg(theme.modal_bg)
            .border_l_1()
            .border_color(theme.card_border)
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_pinch(|_, _, cx| {
                cx.stop_propagation();
            })
            // Header
            .child(
                div()
                    .px_4()
                    .py_3()
                    .bg(theme.card_header_bg)
                    .border_b_1()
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
                            .child(crate::icons::icon_px(
                                crate::icons::Icon::Bell,
                                15.0,
                                theme.accent_text,
                            ))
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(format!("Notifications ({count})")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .when(count > 0, |el| {
                                el.child(
                                    div()
                                        .id("notif-center-clear-all")
                                        .cursor_pointer()
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .hover(|s| s.bg(theme.pill_bg))
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme.text_secondary)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_notification_history(cx);
                                        }))
                                        .child("Clear all"),
                                )
                            })
                            .child(
                                div()
                                    .id("notif-center-close")
                                    .cursor_pointer()
                                    .size(px(26.0))
                                    .rounded_md()
                                    .hover(|s| s.bg(theme.pill_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_notification_center(cx);
                                    }))
                                    .child(crate::icons::icon_px(
                                        crate::icons::Icon::Close,
                                        14.0,
                                        theme.text_secondary,
                                    )),
                            ),
                    ),
            )
            // Indefinite scrollable notification list
            .child(
                div()
                    .id("notif-center-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_scroll(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .when(self.notification_history.is_empty(), |el| {
                        el.child(
                            div()
                                .py_8()
                                .px_4()
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(theme.text_secondary)
                                        .child("No notifications yet"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.text_muted)
                                        .text_center()
                                        .child("All notifications are kept here indefinitely until cleared."),
                                ),
                        )
                    })
                    .children(
                        self.notification_history
                            .iter()
                            .enumerate()
                            .map(|(idx, item)| {
                                let nid = item.id;
                                let item_anim_id = gpui::ElementId::Name(
                                    format!("notif-center-item-{nid}-{anim_seq}").into(),
                                );
                                let stagger_ms = (idx.min(10) as u64) * 35;
                                let total_ms = 260 + stagger_ms;
                                let start_frac = (stagger_ms as f32) / (total_ms as f32);
                                div()
                                    .id(gpui::ElementId::Name(
                                        format!("notif-history-{nid}").into(),
                                    ))
                                    .relative()
                                    .w_full()
                                    .px_3p5()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(if item.is_error {
                                        theme.danger_soft
                                    } else {
                                        theme.card_bg
                                    })
                                    .border_1()
                                    .border_color(if item.is_error {
                                        theme.danger
                                    } else {
                                        theme.card_border
                                    })
                                    .flex()
                                    .items_start()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .mt(px(5.0))
                                            .size(px(8.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(if item.is_error {
                                                theme.danger
                                            } else {
                                                theme.accent
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(if item.is_error {
                                                        theme.danger_text
                                                    } else {
                                                        theme.text_primary
                                                    })
                                                    .child(crate::selectable_text::selectable_text(
                                                        format!("notif-hist-txt-{nid}"),
                                                        item.text.clone(),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.text_muted)
                                                    .child(crate::selectable_text::selectable_text(
                                                        format!("notif-hist-ts-{nid}"),
                                                        item.timestamp.clone(),
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(gpui::ElementId::Name(
                                                format!("notif-history-del-{nid}").into(),
                                            ))
                                            .cursor_pointer()
                                            .flex_shrink_0()
                                            .size(px(22.0))
                                            .rounded_md()
                                            .hover(|s| s.bg(theme.pill_bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.remove_notification_history_item(nid, cx);
                                            }))
                                            .child(crate::icons::icon_px(
                                                crate::icons::Icon::Close,
                                                12.0,
                                                theme.text_muted,
                                            )),
                                    )
                                    .with_animation(
                                        item_anim_id,
                                        gpui::Animation::new(std::time::Duration::from_millis(
                                            total_ms,
                                        ))
                                        .with_easing(gpui::ease_out_quint()),
                                        move |el, t| {
                                            if closing {
                                                el.left(px(t * 360.0)).opacity(1.0 - t)
                                            } else {
                                                let local_t = ((t - start_frac)
                                                    / (1.0 - start_frac).max(0.01))
                                                .clamp(0.0, 1.0);
                                                el.left(px((1.0 - local_t) * 340.0))
                                                    .opacity(local_t)
                                            }
                                        },
                                    )
                            }),
                    ),
            )
            .with_animation(
                drawer_anim_id,
                gpui::Animation::new(std::time::Duration::from_millis(260))
                    .with_easing(gpui::ease_out_quint()),
                move |el, t| {
                    let p = if closing { 1.0 - t } else { t };
                    el.right(px(-(1.0 - p) * 380.0)).opacity(p)
                },
            )
    }
}

impl Render for NeonePlayApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sys_dark = detect_system_dark_mode(Some(window));
        if sys_dark != self.system_dark_mode {
            self.system_dark_mode = sys_dark;
            text_input::set_input_dark_mode(self.is_dark_mode());
        }
        // Keep root focus active when nothing else is focused so Ctrl+K / Escape always work immediately
        if window.focused(cx).is_none() {
            self.root_focus_handle.focus(window, cx);
        }
        let theme = self.theme();

        div()
            .id("neoneplay-root")
            .track_focus(&self.root_focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let mods = &event.keystroke.modifiers;
                let primary = mods.control || mods.platform;
                if primary && !mods.alt && event.keystroke.key.eq_ignore_ascii_case("k") {
                    this.focus_search_bar(window, cx);
                    cx.stop_propagation();
                    return;
                }
                let in_text_input = this.active_menu.is_some()
                    || this.search_input.read(cx).focus_handle.is_focused(window)
                    || this.card_editor.editing_row.is_some()
                    || this.card_editor.adding_on_card.is_some();
                // Copy active selectable text anywhere (works even inside modals if no input is focused)
                if primary
                    && !mods.alt
                    && !mods.shift
                    && event.keystroke.key.eq_ignore_ascii_case("c")
                    && !this.search_input.read(cx).focus_handle.is_focused(window)
                    && this.card_editor.editing_row.is_none()
                    && this.card_editor.adding_on_card.is_none()
                    && let Some(sel) = crate::selectable_text::selected_text()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(sel));
                    this.show_toast("Copied selection", false, cx);
                    cx.stop_propagation();
                    return;
                }
                if primary && !mods.alt && !in_text_input {
                    if event.keystroke.key.eq_ignore_ascii_case("z") {
                        if mods.shift {
                            this.redo_canvas(cx);
                        } else {
                            this.undo_canvas(cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    if !mods.shift && event.keystroke.key.eq_ignore_ascii_case("y") {
                        this.redo_canvas(cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                if !primary
                    && !mods.alt
                    && !in_text_input
                    && matches!(event.keystroke.key.as_str(), "delete" | "backspace")
                    && this.remove_selected_nodes(cx)
                {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" {
                    if crate::selectable_text::clear_selection() {
                        cx.notify();
                    }
                    if this.notification_center_open {
                        this.close_notification_center(cx);
                        cx.stop_propagation();
                    } else if this.active_menu.is_some() {
                        this.close_menu(cx);
                        cx.stop_propagation();
                    } else if !this.search_results_dismissed {
                        this.search_results_dismissed = true;
                        cx.notify();
                    } else if !this.hub.selected_nodes.is_empty()
                        || this.hub.selected_lo_uri.is_some()
                    {
                        this.hub.selected_nodes.clear();
                        this.hub.selected_lo_uri = None;
                        cx.notify();
                    }
                }
            }))
            .relative()
            .size_full()
            .bg(theme.canvas_bg)
            .text_color(theme.text_primary)
            .overflow_hidden()
            // Full-screen interactive Canvas layer (z-0)
            .child(self.render_canvas(window, cx))
            // Floating Top Header bar (z-10)
            .child(self.render_header(window, cx))
            // Active or Closing Unified Menu overlay (z-20, 200ms enter & exit transitions)
            .when(self.active_menu.is_some() || self.closing_menu.is_some(), |el| {
                el.child(self.render_unified_menu(window, cx))
            })
            // Right-side Notification Center drawer (indefinite log; notifications swipe in from the right)
            .when(
                self.notification_center_open || self.notification_center_closing,
                |el| el.child(self.render_notification_center(cx)),
            )
            // Toast notifications (top-right below the header; auto-dismiss after configured delay unless hovered; swipe out to right)
            .when(
                !self.toasts.is_empty() && !self.notification_center_open,
                |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(HEADER_HEIGHT + 12.0))
                            .right_4()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap_2()
                            .children(self.toasts.clone().into_iter().map(|toast| {
                                let tid = toast.id;
                                let dismissing = toast.dismissing;
                                let toast_box_id =
                                    gpui::ElementId::Name(format!("toast-box-{tid}").into());
                                let toast_anim_id = gpui::ElementId::Name(
                                    format!(
                                        "toast-{}-{tid}",
                                        if dismissing { "out" } else { "in" }
                                    )
                                    .into(),
                                );
                                let dismiss_id =
                                    gpui::ElementId::Name(format!("dismiss-toast-{tid}").into());
                                div()
                                    .id(toast_box_id)
                                    .relative()
                                    .hover_listener_mode(
                                        gpui::HoverListenerMode::InputModalityIndependent,
                                    )
                                    .on_hover(cx.listener(move |this, &hovered, _, cx| {
                                        this.set_toast_hovered(tid, hovered, cx);
                                    }))
                                    .max_w(px(420.0))
                                    .px_4()
                                    .py_2p5()
                                    .rounded_xl()
                                    .shadow_lg()
                                    .bg(if toast.is_error {
                                        theme.danger
                                    } else {
                                        theme.card_bg
                                    })
                                    .border_1()
                                    .border_color(if toast.is_error {
                                        theme.danger
                                    } else if toast.hovered {
                                        theme.accent_border
                                    } else {
                                        theme.card_border
                                    })
                                    .text_color(if toast.is_error {
                                        rgb(0xffffff)
                                    } else {
                                        theme.text_primary
                                    })
                                    .text_sm()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        div()
                                            .size(px(8.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(if toast.is_error {
                                                rgb(0xffffff)
                                            } else {
                                                theme.accent
                                            }),
                                    )
                                    .child(div().flex_1().min_w_0().child(
                                        crate::selectable_text::selectable_text(
                                            format!("toast-txt-{tid}"),
                                            toast.text,
                                        ),
                                    ))
                                    .child(
                                        div()
                                            .id(dismiss_id)
                                            .cursor_pointer()
                                            .flex_shrink_0()
                                            .size(px(22.0))
                                            .rounded_md()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(|s| {
                                                s.bg(if toast.is_error {
                                                    theme.danger_soft
                                                } else {
                                                    theme.pill_bg
                                                })
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.dismiss_toast(tid, cx);
                                            }))
                                            .child(crate::icons::icon_px(
                                                crate::icons::Icon::Close,
                                                13.0,
                                                if toast.is_error {
                                                    rgb(0xffffff)
                                                } else {
                                                    theme.text_secondary
                                                },
                                            )),
                                    )
                                    .with_animation(
                                        toast_anim_id,
                                        gpui::Animation::new(std::time::Duration::from_millis(240))
                                            .with_easing(gpui::ease_out_quint()),
                                        move |el, t| {
                                            if dismissing {
                                                el.left(px(t * 440.0)).opacity(1.0 - t)
                                            } else {
                                                el.left(px((1.0 - t) * 420.0)).opacity(t)
                                            }
                                        },
                                    )
                            })),
                    )
                },
            )
    }
}

fn register_bundled_fonts(cx: &mut App) {
    let fonts = vec![
        std::borrow::Cow::Borrowed(
            include_bytes!("../assets/fonts/IBMPlexSans-Regular.ttf").as_slice(),
        ),
        std::borrow::Cow::Borrowed(
            include_bytes!("../assets/fonts/IBMPlexSans-Medium.ttf").as_slice(),
        ),
        std::borrow::Cow::Borrowed(
            include_bytes!("../assets/fonts/IBMPlexSans-SemiBold.ttf").as_slice(),
        ),
        std::borrow::Cow::Borrowed(
            include_bytes!("../assets/fonts/IBMPlexSans-Bold.ttf").as_slice(),
        ),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        tracing::error!("failed to register bundled IBM Plex Sans fonts: {err:#}");
    }
}

/// Entry helper used by both native desktop and WASM web binaries.
pub fn open_main_window(cx: &mut App) {
    register_bundled_fonts(cx);
    let bounds = gpui::Bounds::centered(None, gpui::size(px(1400.0), px(900.0)), cx);
    cx.open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("NE:ONE Play — ONE Record 2026-07".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        |_, cx| cx.new(NeonePlayApp::new),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}
