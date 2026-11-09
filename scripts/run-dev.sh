#!/bin/bash

# Exit immediately if a command exits with a non-zero status
set -e

# Resolve script directory absolutely to prevent relative path bugs
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

# Print versions before starting services
# Print versions before starting services
API_VERSION=$(bun -e "
const fs = require('fs');
try {
  const content = fs.readFileSync('api/Cargo.toml', 'utf8');
  const match = content.match(/^version\s*=\s*\"([^\"]+)\"/m);
  console.log(match ? match[1] : '0.1.0');
} catch (e) {
  console.log('0.1.0');
}
" 2>/dev/null || echo "0.1.0")

CLIENT_VERSION=$(bun -e "console.log(require('./client/package.json').version)" 2>/dev/null || echo "0.1.0")
ADMIN_VERSION=$(bun -e "console.log(require('./admin/package.json').version)" 2>/dev/null || echo "0.0.0")

echo "=================================================="
echo "🚀 Starting Caxur Development Environment..."
echo "🔹 Rust Axum API version:    v$API_VERSION"
echo "🔹 Next.js Client version:   v$CLIENT_VERSION"
echo "🔹 React Vite Admin version:  v$ADMIN_VERSION"
echo "=================================================="

ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

read_env_port() {
  local ENV_FILE=$1
  local DEFAULT_PORT=$2
  if [ -f "$ENV_FILE" ]; then
    local VAL
    VAL=$(grep -E '^[[:space:]]*PORT=' "$ENV_FILE" | tail -n 1 | cut -d'=' -f2 | tr -d ' "\r\t' || true)
    if [[ "$VAL" =~ ^[0-9]+$ ]]; then
      echo "$VAL"
      return
    fi
  fi
  echo "$DEFAULT_PORT"
}

API_PORT=$(read_env_port "$ROOT_DIR/api/.env" 3000)
ADMIN_PORT=$(read_env_port "$ROOT_DIR/admin/.env.local" 3001)
CLIENT_PORT=$(read_env_port "$ROOT_DIR/client/.env.local" 3002)

# Function to kill process listening on a specific TCP port
kill_port() {
  local PORT=$1
  if [[ ! "$PORT" =~ ^[0-9]+$ ]]; then
    return
  fi
  if command -v lsof &> /dev/null; then
    local PID
    PID=$(lsof -t -iTCP:"$PORT" -sTCP:LISTEN -P -n || true)
    if [ -n "$PID" ]; then
      echo "⚠️  Port $PORT listener is currently in use by PID $PID. Stopping it..."
      kill -9 $PID 2>/dev/null || true
    fi
  fi
}

echo "🧹 Cleaning up potentially conflicting ports..."
kill_port "$API_PORT"    # API
kill_port "$ADMIN_PORT"  # Admin
kill_port "$CLIENT_PORT" # Client
kill_port 6274           # MCP Inspector

# Cleanup function on exit or interrupt
cleanup() {
  if [ "${CLEANUP_DONE:-false}" = "true" ]; then
    return
  fi
  CLEANUP_DONE=true

  echo ""
  echo "🛑 Shutting down development environment..."
}
trap cleanup SIGINT SIGTERM EXIT



echo "🗄️ Running database migrations..."
cd api
cargo sqlx database setup
cd ..

# Start all services concurrently via our custom orchestrator which keeps
# active service URLs pinned as a sticky footer at the bottom of the terminal output
bun run "$SCRIPT_DIR/run-dev-orchestrator.ts"
