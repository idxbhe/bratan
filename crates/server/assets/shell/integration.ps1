# Bratan shell integration for PowerShell: reports the working directory (OSC 7) and prompt marks (OSC 133).
if ($env:TERM_PROGRAM -ne 'bratan' -or $global:__BratanIntegrated) { return }
$global:__BratanIntegrated = $true
$global:__BratanOrigPrompt = $function:prompt
$global:__BratanStarted = $false

function global:prompt {
    $ok = $?
    $esc = [char]27
    $out = ''
    if ($global:__BratanStarted) { $out += "$esc]133;D;$([int](-not $ok))$esc\" }
    $global:__BratanStarted = $true
    if ($PWD.Provider.Name -eq 'FileSystem') {
        $p = ($PWD.ProviderPath -replace '\\', '/')
        $out += "$esc]7;file://$($env:COMPUTERNAME)/$([uri]::EscapeUriString($p))$esc\"
    }
    $out += "$esc]133;A$esc\"
    $text = & $global:__BratanOrigPrompt
    "$out$text$esc]133;B$esc\"
}
