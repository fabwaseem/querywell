# User guide

All shortcuts are listed under F1.

## Connect

Press Ctrl+Shift+N and choose the database. You can paste a connection URL to fill in the form.

- **Environment.** Production gets a striped edge and asks for the connection's name before every write.
- **Read-only** refuses writes. The database is asked to refuse them too.
- **Encryption** has four levels. Use the strictest one your server allows.
- **SSH tunnel** works with a password, a key file or an agent. The first time, compare the shown key with your server's.

## Run a query

- Ctrl+Enter runs the statement under the cursor, or the selection.
- Ctrl+Shift+Enter runs everything.
- Esc cancels. Rows that arrived stay.
- Ctrl+Space completes. After JOIN it offers whole joins.

## Change data with SQL

Run a single UPDATE or DELETE. Before anything is saved you see:

- how many rows change, with a count for each old and new value
- the rows themselves, up to 200 for each table
- rows in other tables that go with a DELETE
- whether you can undo it

Press the button to save, or Esc to leave everything as it was. If someone changes those rows in the meantime, nothing runs and you are told.

Some changes cannot be shown first, for example on a table without a key. Querywell says why and lets you decide.

Inside your own transaction (after BEGIN) and in scripts of several statements there is no preview.

## Edit in the grid

Open a table, press Enter on a cell and type. Edits wait and are marked. Ctrl+S shows them with the exact SQL, and saves them in one transaction.

## Undo a saved change

Open **Changes** in the sidebar and press **Undo**. You see what will be put back and the SQL that does it.

- Rows that were changed again since are left alone.
- **Save as a script** writes the SQL to a file, for a ticket or a colleague.
- An undo can be undone.

Under **Settings, Your data** you choose how long the old rows stay: not at all, 7, 30 or 90 days.

## Import and export

Right-click a table or use the export button of a result. An import runs in one transaction, so a bad row adds nothing. MySQL's MyISAM tables cannot do that.

## Ask for SQL

This is optional and off until you set it up. Use your own Anthropic key or a local model with a compatible address. Querywell sends the names of tables and columns with your question, never rows. It shows what it sends and never runs the answer.

## See and hear it better

Ctrl+Plus and Ctrl+Minus scale everything from 90% to 150%. The whole app works by keyboard. Contrast themes are supported on Windows. No screen reader has been tried yet, so [tell us](../SUPPORT.md) what does not work.
