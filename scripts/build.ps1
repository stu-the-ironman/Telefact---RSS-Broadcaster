param(
    [ValidateSet("Debug", "Release")]
    [string]$Config = "Debug"
)

Write-Host "Building Telefact ($Config)..." -ForegroundColor Cyan
cargo build --$Config
if ($LASTEXITCODE -eq 0) {
    Write-Host "Build succeeded." -ForegroundColor Green
} else {
    Write-Host "Build failed." -ForegroundColor Red
    exit $LASTEXITCODE
}
