# Getting Started — Complete Local Demo & Live Replay Guide

This guide walks you through running **NE:ONE Play** locally (Native Desktop or Web/WASM) with a **2-server ONE Record 2026-07** setup (Airline + Forwarder) and watching **20 live cross-server interactions** unfold in real time.

---

## 1. Enter the Dev Environment

### With Nix (Recommended on NixOS / Linux / macOS)
```bash
nix develop
```
This provides Rust stable, `wasm32-unknown-unknown`, `trunk`, `wasm-bindgen-cli`, and all native GPUI graphics dependencies.

### Without Nix
Install Rust (`rustup`), the WASM target, and Trunk:
```bash
rustup target add wasm32-unknown-unknown
cargo install trunk
```

---

## 2. Start the Local Proxy + Two ONE Record Servers

### Terminal 1 — Start the CORS/Auth Proxy (Port `8088`)
NE:ONE Play routes requests through the proxy by default so both Native and Web/WASM builds work without CORS issues:
```bash
cargo run -p neoneplay-proxy
```

### Terminal 2 — Start the Two ONE Record 2026-07 Servers (`:8081` Airline & `:8082` Forwarder)

**Option A — Instant Local Rust Servers (No Docker required):**
```bash
./scripts/scenario.sh up-mock
```

**Option B — Two Real NE:ONE v3.0.1 Servers (Requires Docker):**
```bash
./scripts/scenario.sh up-neone
```

Both options expose identical endpoints:
- **Server A (Airline)**: `http://127.0.0.1:8081`
- **Server B (Forwarder)**: `http://127.0.0.1:8082`

---

## 3. Launch NE:ONE Play

### Native Desktop App (Terminal 3)
```bash
cargo run -p neoneplay-app
```
> Dependencies (`gpui`, `wgpu`, `taffy`, `cosmic-text`) are pre-configured with `opt-level = 2` in `Cargo.toml`, so `cargo run` is smooth right out of the box.

### Web App (WebAssembly via Trunk)
```bash
cd crates/neoneplay-app
trunk serve
```
Then open `http://127.0.0.1:8080` in a WebGPU/WebGL2-capable browser.

---

## 4. Connect Both Servers in NE:ONE Play

1. Click the **⚙** icon in the top-right header tray to open the unified menu on the **Servers** tab.
2. Add **Server A (Airline)**:
   - **Organization Name**: `Airline NE:ONE`
   - **Server Base URL**: `http://127.0.0.1:8081`
   - **Card Color**: Rose (`#E11D48`)
   - **Auth**: `No Auth` · **Route via Proxy**: `On`
   - Click **Save Server Connection**, then click **Discover** to inspect its advertised ontologies (`cargo/3.3.0`, `api/2.3.0`, etc.).
3. Add **Server B (Forwarder)**:
   - **Organization Name**: `Forwarder NE:ONE`
   - **Server Base URL**: `http://127.0.0.1:8082`
   - **Card Color**: Amber (`#F59E0B`)
   - **Auth**: `No Auth` · **Route via Proxy**: `On`
   - Click **Save Server Connection** and **Discover**.

> All server connections, colors, ontologies, and settings are persisted automatically across restarts.

---

## 5. Run the Live 2-Server Replay Demo

In a new terminal, start the 20-step cross-server scenario over **2 minutes** (all 20 operations fire at random offsets inside the duration):

```bash
./scripts/scenario.sh start --duration 2min
```

*(Tip: Use `--duration 30s --seed 42` for a fast, reproducible 30-second run, or `--no-auto-accept` if you want to manually Approve/Reject `ChangeRequest`s in the **Workflows** tab!)*

At `t=0`, the CLI prints the seeded starting URIs:
```text
==================================================================
  Seeded 2-Server ONE Record 2026-07 Baseline
  Server A (Airline):   http://127.0.0.1:8081
  Server B (Forwarder): http://127.0.0.1:8082
------------------------------------------------------------------
  Waybill (Forwarder):  http://127.0.0.1:8082/logistics-objects/lo-...
  Shipment (Forwarder): http://127.0.0.1:8082/logistics-objects/lo-...
  Piece #1 (Forwarder): http://127.0.0.1:8082/logistics-objects/lo-...
  Airline Org:          http://127.0.0.1:8081/logistics-objects/lo-...
==================================================================
```

### Watch It Live in NE:ONE Play
1. Paste the **Shipment** (or **Waybill**) URI into the top search bar and click **Add**.
2. Click the **○ Watch** button in the top-right tray to switch to **● Live** (polls open cards every 8s).
3. Click the **⌄** chevron on the card to expand its properties, and click the **`⛓`** badge on the right edge of the card to spawn linked cards (`Waybill`, `Piece`s, `Uld`, `TransportMovement LH400`, `SecurityDeclaration`) across both servers—color-coded by organization stripe!
4. As the 20 cross-server operations execute over the 2-minute window, you will see:
   - **`Δ N`** change badges appear on updated cards.
   - Added (`+ NEW`) and modified (`was: ...`) properties highlighted directly on the card rows.
   - Click **H** in the header (or **History** on any card) to explore the **Live Feed**, **Selected Item** snapshots, and **Server Audit Trail (`?at=` time-travel)**.
   - Click **Events** on the Shipment card to inspect the incoming `LogisticsEvent`s and Cargo 3.3.0 `StatusUpdateEvent`s (`BKD`, `MAN`, `DEP`, `ARR`, `DLV`).
   - Open the **Ontologies** tab to toggle historic ONE Record versions (`2026-07`, `2025-07`, `2024-12`, `2023-12`) or paste a custom `.ttl` extension ontology.

---

## 6. Resetting the Demo

To reset both servers back to a clean slate before another run:
```bash
./scripts/scenario.sh reset
```
*(Works automatically for both the local Rust mock servers and the Docker NE:ONE v3.0.1 Compose stack.)*

To stop the Docker NE:ONE stack when finished:
```bash
./scripts/scenario.sh down-neone
```

---

## 7. Quick Single-Server Sandbox & Tests

### Single Pre-Seeded Server (with Auto-Updating `piece-001` every 20s)
```bash
cargo run -p neoneplay-mock-server
# Starting URI: http://127.0.0.1:8090/logistics-objects/shipment-pharma-001
# Trigger an instant update: curl -X POST http://127.0.0.1:8090/_demo/tick
```

### Run Automated Tests
```bash
# All unit & HTTP contract tests (offline)
cargo test --workspace

# Live integration tests against a running NE:ONE server (or local mock server)
NEONE_URL=http://127.0.0.1:8081 cargo test -p neoneplay-core --test neone_integration -- --ignored
```
