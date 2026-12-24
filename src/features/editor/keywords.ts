// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

/**
 * The words worth suggesting. The dialect lists hold every reserved word of the standard,
 * which buries the useful ones. The dialect still decides which of these it knows.
 */
export const useful = new Set(
  `add after all alter always analyze and any as asc auto_increment autoincrement begin between by cascade case
cast change character check clustered collate column columns comment commit concurrently conflict constraint
create cross cube current_date current_time current_timestamp current_user database databases declare default
deferrable deferred delete desc describe distinct do drop duplicate else elseif end enum escape except exec execute
exists explain extension false fetch filter first following for force foreign from full function generated getdate
glob global go grant group grouping having identity if ignore ilike immediate in include index inner insert instead
intersect interval into is isnull join key last lateral left like limit local lock materialized merge modify
natural next no nocheck not nothing notnull null nulls of off offset on only or order outer output over overlaps
partition percent plan policy pragma preceding primary privileges procedure publication range recursive references
refresh regexp reindex rename replace restrict return returning returns revoke right rlike role rollback rollup
row rows savepoint schema schemas select sequence serializable session set sets show similar some start table tables
temp temporary then ties to top transaction trigger true truncate type unbounded union unique unlogged unsigned
update use using vacuum values varying verbose view virtual when where while window with within without
bigint bigserial binary bit blob boolean bytea char date datetime datetime2 datetimeoffset decimal double float
inet int integer json jsonb longblob longtext mediumint mediumtext money nchar ntext numeric nvarchar precision
real serial smallint smallserial text time timestamp timestamptz timetz tinyint uniqueidentifier uuid varbinary
varchar xml year`.split(/\s+/),
);
