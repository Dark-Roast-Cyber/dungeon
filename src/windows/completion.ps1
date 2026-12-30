# Tab completion for dungeon in PowerShell. When there is nothing to complete, PowerShell
# completes file names itself.
Register-ArgumentCompleter -Native -CommandName dungeon, dungeon.exe -ScriptBlock {
    param($word, $line, $cursor)
    $words = @($line.CommandElements | Where-Object { $_.Extent.StartOffset -lt $cursor } |
        ForEach-Object { if ($_ -is [Management.Automation.Language.StringConstantExpressionAst]) { $_.Value } else { $_.Extent.Text } })
    if ($word -eq '') { $words += '' }
    # In a variable, because an empty word would not survive as an argument.
    $env:_DUNGEON_WORDS = $words -join "`n"
    $env:_DUNGEON_COMPLETE = 'powershell'
    try { $found = @(dungeon.exe 2>$null) }
    finally { Remove-Item Env:_DUNGEON_WORDS, Env:_DUNGEON_COMPLETE }
    $found | Where-Object { $_ } | ForEach-Object {
        $name, $help = $_ -split "`t", 2
        if (-not $help) { $help = $name }
        [Management.Automation.CompletionResult]::new($name, $name, 'ParameterValue', $help)
    }
}
