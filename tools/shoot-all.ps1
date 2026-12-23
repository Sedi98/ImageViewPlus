# Opens every file under test-files/ in the release build and saves one window shot each to
# target/ui/shots. Then: python tools/shots.py sheet | diff
$Repo = Split-Path $PSScriptRoot
foreach ($f in Get-ChildItem "$Repo\test-files" -Recurse -File | Sort-Object FullName) {
  $name = "$($f.Directory.Name)__$($f.BaseName)_$($f.Extension.TrimStart('.'))"
  $wait = if ($f.Length -gt 50MB) { 6000 } else { 200 }
  try { & "$PSScriptRoot\ui.ps1" "start $($f.FullName)" "wait $wait" "shot $name" "stop" | Out-Null }
  catch { "FAIL $name $_"; & "$PSScriptRoot\ui.ps1" "stop" }
}
"shots: " + (Get-ChildItem "$Repo\target\ui\shots\*.png").Count
