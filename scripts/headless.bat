@echo off
echo Running Telefact (headless)...
cargo run --features rss -- --headless %*
pause
