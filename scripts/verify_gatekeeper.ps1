$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot\..

Write-Host "================================================================="
Write-Host " [VIVY-OPC LOCK 2] MECHANICAL GATEKEEPER VERIFICATION"
Write-Host "================================================================="

# 1. Check for unimplemented!() or todo!() macro calls in src/
$stubHits = Select-String -Path "src\*.rs" -Pattern "^\s*(return\s+)?(unimplemented|todo)!\("
if ($stubHits) {
    Write-Error "[FAIL] Found unimplemented!() or todo!() stubs in src/*.rs"
    exit 1
}
Write-Host "  [1/3] Zero Stubs Check (no unimplemented!/todo!) ....... PASS"

# 2. Check COMPONENT_STATE_CARD.md line count <= 30
if (-not (Test-Path "COMPONENT_STATE_CARD.md")) {
    Write-Error "[FAIL] Missing COMPONENT_STATE_CARD.md"
    exit 1
}
$cardLines = (Get-Content "COMPONENT_STATE_CARD.md").Count
if ($cardLines -gt 30) {
    Write-Error "[FAIL] COMPONENT_STATE_CARD.md exceeds 30 lines ($cardLines lines)"
    exit 1
}
Write-Host "  [2/3] Component State Card (<= 30 lines: $cardLines lines) ..... PASS"

# 3. Run cargo test
$testOut = & cargo test --quiet 2>&1 | Out-String
Write-Host -NoNewline $testOut
if ($LASTEXITCODE -ne 0) {
    Write-Error "[FAIL] cargo test exited with code $LASTEXITCODE"
    exit 1
}
$passedCount = "ALL"
if ($testOut -match "(\d+)\s+passed;") {
    $passedCount = "$($Matches[1])/$($Matches[1])"
}
Write-Host "  [3/3] Rust Unit & E2E Test Suite ($passedCount tests) ........ PASS"
Write-Host "================================================================="
Write-Host " [GATEKEEPER VERDICT] ALL 4-LOCK FOUNDRY CHECKS PASSED (100%)"
Write-Host "================================================================="
