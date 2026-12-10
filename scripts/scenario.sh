#!/usr/bin/env bash
set -euo pipefail

# Convenient CLI wrapper for the 2-server NE:ONE live interaction scenario.
# Examples:
#   ./scripts/scenario.sh up-neone                 # Start 2 real NE:ONE v3.0.1 Docker servers (:8081 & :8082)
#   ./scripts/scenario.sh up-mock                  # Start 2 local Rust mock ONE Record servers (:8081 & :8082)
#   ./scripts/scenario.sh start --duration 2min    # Seed & run 20 random-offset cross-server operations in 2min
#   ./scripts/scenario.sh reset                    # Reset both servers to a clean state

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

CMD="${1:-help}"
case "$CMD" in
  up-neone)
    docker compose -f tests/neone-docker/docker-compose.two-servers.yml up -d
    echo "Started 2 real NE:ONE servers:"
    echo "  Airline:   http://127.0.0.1:8081"
    echo "  Forwarder: http://127.0.0.1:8082"
    ;;
  down-neone)
    docker compose -f tests/neone-docker/docker-compose.two-servers.yml down -v
    ;;
  up-mock)
    NEONE_MOCK_PORT=8081 NEONE_MOCK_LIVE_TICKS=0 cargo run -p neoneplay-mock-server &
    NEONE_MOCK_PORT=8082 NEONE_MOCK_LIVE_TICKS=0 cargo run -p neoneplay-mock-server &
    echo "Started 2 local ONE Record 2026-07 servers:"
    echo "  Airline:   http://127.0.0.1:8081"
    echo "  Forwarder: http://127.0.0.1:8082"
    ;;
  start|seed|reset)
    cargo run -p neoneplay-scenario -- "$@"
    ;;
  *)
    cargo run -p neoneplay-scenario -- --help
    ;;
esac
