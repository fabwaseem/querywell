# Privacy

Querywell has no account, no telemetry, no crash reports and no update check.

## What it contacts

| Address | When |
| --- | --- |
| The database and SSH servers you add | When you connect |
| `api.anthropic.com`, or the address you enter | Only after you set up the assistant and press **Write SQL** |
| fabwaseem.com and github.com | Only when you press a link in Settings, About. They open in your browser |

The Windows setup downloads Microsoft's WebView2 if it is missing.

The assistant sends your question with the names of tables and columns, and never rows. With Anthropic's service, their terms apply. The default model keeps requests for 30 days.

## What it keeps on your computer

| What | Where | Protected |
| --- | --- | --- |
| Passwords and API keys | The system's own keychain | Yes |
| Old and new rows of saved changes | Querywell's data folder | Encrypted for your account |
| Connections without passwords, history, saved queries, open tabs | the same folder | Not encrypted |
| Results over 256 MB | A temporary file | Deleted when the tab closes |

History and saved changes also hold the SQL you ran, with any values you typed into it.

**Settings, Your data** shows the folder, clears the history, turns off the keeping of old rows and exports the rest as one file. Passwords are never exported.

Programs that run under your own account can reach the same data and secrets. Querywell cannot prevent that.
