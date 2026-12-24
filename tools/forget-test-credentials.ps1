# SPDX-License-Identifier: AGPL-3.0-only
# Copyright (C) 2026 Waseem Anjum

# Removes credentials that test runs left in Windows Credential Manager.
# Only names ending in "Querywell (tests)" or "Querywell (custom folder)" are touched. The installed app uses neither.
Add-Type -Namespace Win -Name Cred -MemberDefinition '[DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] public static extern bool CredDeleteW(string target, int type, int flags);'
$found = cmdkey /list | Select-String 'target=(\S+\.Querywell \((tests|custom folder)\))$'
foreach ($m in $found) { [void][Win.Cred]::CredDeleteW($m.Matches[0].Groups[1].Value, 1, 0) }
"Removed $(@($found).Count) test credential(s)"
