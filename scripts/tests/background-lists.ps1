# background-lists.ps1: work the launcher does beside its window runs in a space of its own, which knows only the
# functions and variables named in a list. One left out is found by the player, as "... is not recognized", and in the
# updater that means no update at all (3.9.1 to 3.11.0). This reads every such list and follows the calls.
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\tests\background-lists.ps1 [-Scripts <folder>]
param([string]$Scripts = (Split-Path -Parent $PSScriptRoot))
$ErrorActionPreference = 'Stop'
$defs = @{}; $global = @{}; $blocks = @{}; $main = $null
foreach ($file in Get-ChildItem -LiteralPath $Scripts -Filter '*.ps1') {
    $errors = $null
    $tree = [Management.Automation.Language.Parser]::ParseFile($file.FullName, [ref]$null, [ref]$errors)
    if ($file.Name -eq 'launcher-gui.ps1') { $main = $tree } elseif ($file.Name -notin 'camera-suite.ps1', 'launcher-trophies.ps1', 'graphics-memory.ps1') { continue }
    foreach ($f in $tree.FindAll({ param($n) $n -is [Management.Automation.Language.FunctionDefinitionAst] }, $true)) { if (-not $defs.ContainsKey($f.Name)) { $defs[$f.Name] = $f } }
    foreach ($s in $tree.EndBlock.Statements) {
        if ($s -is [Management.Automation.Language.AssignmentStatementAst] -and $s.Left -is [Management.Automation.Language.VariableExpressionAst]) { $global[$s.Left.VariablePath.UserPath] = $true; $blocks[$s.Left.VariablePath.UserPath] = $s.Right }
    }
}
function Get-Calls($Ast) {
    @($Ast.FindAll({ param($n) $n -is [Management.Automation.Language.CommandAst] }, $true) | ForEach-Object { $_.GetCommandName() } | Where-Object { $_ -and $defs.ContainsKey($_) } | Select-Object -Unique)
}
$lists = 0; $bad = 0
foreach ($owner in @($defs.Values)) {
    $names = @($owner.Body.FindAll({ param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -eq '$fnList' }, $true))
    if (-not $names.Count) { continue }
    $lists++
    $listed = @($names | ForEach-Object { $_.Right.FindAll({ param($n) $n -is [Management.Automation.Language.StringConstantExpressionAst] }, $true) } | ForEach-Object { $_.Value })
    $vars = @($owner.Body.FindAll({ param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] -and $n.Left.Extent.Text -eq '$vars' }, $true) |
            ForEach-Object { $_.Right.FindAll({ param($n) $n -is [Management.Automation.Language.HashtableAst] }, $true) } | ForEach-Object { $_.KeyValuePairs } | ForEach-Object { $_.Item1.Extent.Text })
    # What the work itself calls ($RunUpdateApply and the like, given to Start-Background), not only what the listed functions call.
    foreach ($start in @($owner.Body.FindAll({ param($n) $n -is [Management.Automation.Language.CommandAst] -and $n.GetCommandName() -eq 'Start-Background' }, $true))) {
        $work = $start.CommandElements[1]
        $body = if ($work -is [Management.Automation.Language.ScriptBlockExpressionAst]) { $work } elseif ($work -is [Management.Automation.Language.VariableExpressionAst]) { $blocks[$work.VariablePath.UserPath] }
        if (-not $body) { $bad++; "FAIL $($owner.Name): the work given to Start-Background was not found: $($work.Extent.Text)"; continue }
        foreach ($call in Get-Calls $body) {
            if ($listed -notcontains $call) { $bad++; "FAIL $($owner.Name): its work calls $call, which is not in the list" }
        }
    }
    foreach ($name in $listed) {
        if (-not $defs.ContainsKey($name)) { $bad++; "FAIL $($owner.Name): $name is in the list, but there is no such function"; continue }
        foreach ($call in Get-Calls $defs[$name].Body) {
            if ($listed -notcontains $call) { $bad++; "FAIL $($owner.Name): $name calls $call, which is not in the list" }
        }
        # A variable of the script that a listed function reads and does not set itself.
        $own = @($defs[$name].Body.FindAll({ param($n) $n -is [Management.Automation.Language.AssignmentStatementAst] }, $true) | ForEach-Object { $_.Left.Extent.Text.TrimStart('$') })
        $params = @($defs[$name].Parameters) + @(if ($defs[$name].Body.ParamBlock) { $defs[$name].Body.ParamBlock.Parameters }) | Where-Object { $_ } | ForEach-Object { $_.Name.VariablePath.UserPath }
        foreach ($v in @($defs[$name].Body.FindAll({ param($n) $n -is [Management.Automation.Language.VariableExpressionAst] }, $true) | ForEach-Object { $_.VariablePath.UserPath } | Select-Object -Unique)) {
            if ($global.ContainsKey($v) -and $own -notcontains $v -and $params -notcontains $v -and $vars -notcontains $v) { $bad++; "FAIL $($owner.Name): $name reads `$$v, which is not handed over" }
        }
    }
}
if ($lists -lt 3) { $bad++; "FAIL only $lists lists found: this test no longer reads the launcher" }
"$(if ($bad) { 'FAILED' } else { 'PASS' }): $lists lists, $bad faults"
exit $(if ($bad) { 1 } else { 0 })
