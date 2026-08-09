Write-Host "Running Telefact..." -ForegroundColor Cyan
cargo run
if ($LASTEXITCODE -ne 0) {
    Write-Host "Telefact exited with code $LASTEXITCODE" -ForegroundColor Red
}
