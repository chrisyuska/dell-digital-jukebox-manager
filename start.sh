#!/usr/bin/env bash
set -e

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" >/dev/null 2>&1 && pwd)"
cd "$DIR"

echo "======================================================="
echo "   Dell Digital Jukebox (1st Gen) Modern Manager"
echo "======================================================="

# Build frontend web assets
echo "Building frontend web assets..."
npm run build

# Build Rust server binary
echo "Compiling Rust server..."
~/.cargo/bin/cargo build --bin dell-dj-server

PORT="${PORT:-5174}"
# Check if port is in use and increment if needed
while ss -tuln 2>/dev/null | grep -q ":$PORT "; do
    PORT=$((PORT + 1))
done

echo "Starting Dell Digital Jukebox Manager on http://localhost:$PORT"

# Open browser if available
if command -v xdg-open >/dev/null 2>&1; then
    (sleep 1 && xdg-open "http://localhost:$PORT" 2>/dev/null) &
elif command -v open >/dev/null 2>&1; then
    (sleep 1 && open "http://localhost:$PORT" 2>/dev/null) &
fi

FRONTEND_DIST="$DIR/dist" PORT="$PORT" "$DIR/target/debug/dell-dj-server"
