<p align="center">
  <img width="200" height="200" src="assets/neoneplay_logo.png" alt="NE:ONE Play Logo">
</p>

<h1 align="center">✨ NE:ONE Play ✨</h1>

<p align="center">
  A high-performance, GPU-accelerated visual editor and inspector for <strong>IATA ONE Record 2026-07</strong> (API 2.3.0 / Cargo Ontology 3.3.0), built in <strong>Rust</strong> with <strong>GPUI</strong> for both <strong>Native Desktop</strong> and <strong>Web (WebAssembly)</strong>.
</p>

---

## Highlights

- **Rust + GPUI 0.3 (Native & Web)**: GPU-rendered 120fps infinite canvas (Metal, Vulkan, DirectX 12 on desktop; WebGPU/WebGL2 via `gpui_platform_web` + Trunk in the browser).
- **1-to-1 Classic Design**: Preserves the familiar dotted canvas, floating bezier edges, violet-and-slate pill header, `LOCard` nodes with organization color stripes, 3-state card expansion, property tree, inline staged editing, and dark/light themes.
- **Full IATA ONE Record 2026-07 Support**:
  - **Multi-Ontology Support**: All historic ONE Record releases (`2026-07` [Cargo 3.3.0 / API 2.3.0] default, `2025-07`, `2024-12`, `2023-12`) selectable simultaneously alongside custom internal `.ttl` extension ontologies parsed at runtime. Each server displays its discovered supported ontologies in the Server Manager.
  - **Native History & Live Change Visualization**: Automatic field-level diffing (`+ NEW`, `~ old → new`, `- DEL`) highlighted directly on open `LOCard` nodes, a **Live Watch** polling mode, per-card revision snapshots, and a dedicated **History** timeline modal.
  - `GET /` Server Information discovery, `GET`/`POST`/`HEAD`/`PATCH` Logistics Objects (with recursive JSON-LD `@graph` resolution).
  - `LogisticsEvent`, Cargo 3.3.0 **`StatusUpdateEvent`**, and API 2.3.0 **Bulk Logistics Events** across multi-selected cards.
  - **Audit Trail** & `?at=<timestamp>` time-travel revision viewer.
  - **Action Requests Hub** (`ChangeRequest`, `SubscriptionRequest`, `AccessDelegationRequest`, `VerificationRequest`) with Accept / Reject / Revoke lifecycle actions.
  - **Subscriptions** (`POST`/`GET /subscriptions`), **Access Delegations** (`POST /access-delegations`), and **Verification Requests** (`POST /verification-requests`).
- **Modern Persistent Server Manager**:
  - Connections persist across restarts (OS config dir + OS Keyring on native; `localStorage` on web).
  - Supports **No Auth**, **Static Bearer** (with JWT inspection), **OAuth2 Client Credentials**, **OIDC / SAML Broker PKCE SSO** (with `kc_idp_hint` and loopback/browser login), **RFC 8693 Downstream Token Exchange**, and **Shared Auth Profiles**.
  - Proactive automatic token renewal before expiry + automatic 401 refresh-and-retry.
  - **Proxy-by-Default** (`neoneplay-proxy`) for seamless CORS-free browser & desktop access.

## Workspace Layout

| Crate | Purpose |
|---|---|
| `crates/neoneplay-ontology` | Build-time `.ttl` parser generating Cargo 3.3.0, API 2.3.0 & Core Code Lists metadata |
| `crates/neoneplay-auth` | Multi-method auth, OIDC/SAML PKCE SSO, RFC 8693 token exchange, JWT inspection, auto-renewal |
| `crates/neoneplay-core` | Async ONE Record 2.3.0 client, recursive JSON-LD `@graph` engine, `api:Change` builder, `CanvasDocument` |
| `crates/neoneplay-storage` | Cross-platform persistence (OS config + Keyring on native; Web Storage on WASM) |
| `crates/neoneplay-proxy` | Lightweight Axum CORS/auth reverse proxy & COOP/COEP static server for web deployments |
| `crates/neoneplay-ui` | Shared GPUI 0.3 UI (Header, Canvas, `LOCard`, Server Manager, Create LO, Events, 1R Hub, Network IO) |
| `crates/neoneplay-app` | Unified Native Desktop & WebAssembly (`Trunk`) application entrypoint |

## Getting Started

### Using Nix (Recommended on NixOS / Linux / macOS)
```bash
nix develop
```

### Run Native Desktop App
```bash
# Start the local CORS/auth proxy (optional for native, enabled by default)
cargo run -p neoneplay-proxy &

# Launch the native GPUI desktop client
cargo run -p neoneplay-app
```

### Run Web (WASM) App
```bash
# 1. Start the proxy
cargo run -p neoneplay-proxy &

# 2. Serve the WASM GPUI client via Trunk (proxies /proxy -> 127.0.0.1:8088)
cd crates/neoneplay-app
trunk serve
```
Or build a self-hosted production bundle:
```bash
(cd crates/neoneplay-app && trunk build --release)
cargo run --release -p neoneplay-proxy
# Open http://127.0.0.1:8088
```

## Testing

### Unit & Contract Tests (Offline)
```bash
cargo test --workspace
```

### Live NE:ONE v3.0.1 Integration Tests
```bash
# Start NE:ONE v3.0.1 (API 2.3.0 / Cargo 3.3.0)
docker compose -f tests/neone-docker/docker-compose.yml up -d

# Run full lifecycle integration tests
NEONE_URL=http://localhost:8080 cargo test -p neoneplay-core --test neone_integration -- --ignored
```

## License
Dual-licensed under MIT or Apache-2.0.
