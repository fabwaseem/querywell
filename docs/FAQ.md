# Questions

**Is it really free?** Yes. Everything is included, and the source is open under AGPL-3.0.

**Does a preview change anything?** No rows are saved. The statement does run and is rolled back, so triggers fire, sequences move on and the rows are locked for a moment.

**Can it undo any change?** No. It can undo an UPDATE or DELETE, or edits from the grid, that Querywell itself saved, on a table with a key, up to 10,000 rows or 16 MB. It tells you beforehand when it cannot.

**Is undo a backup?** No. It knows only the changes made in Querywell.

**Why does my system warn me about the download?** The files are not signed. [INSTALL.md](INSTALL.md) shows how to check them.

**Does it work with SQL Server?** The code is there, but nobody has tried it on a real server. Please report what happens.

**Does it run on Linux or macOS?** Not yet. Contributions are welcome.

**Can the assistant see my data?** It gets names of tables and columns, never rows. It is off until you set it up.
