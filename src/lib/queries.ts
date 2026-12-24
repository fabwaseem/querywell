// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Waseem Anjum

import { useQuery } from "@tanstack/react-query";
import { type Catalog, ipc } from "./ipc";

export const useCatalog = (connection: string | null) =>
  useQuery({
    queryKey: [connection, "catalog"],
    queryFn: () => ipc.catalog(connection ?? ""),
    enabled: connection !== null,
  });
export const useDetail = (connection: string, schema: string, table: string) =>
  useQuery({
    queryKey: [connection, "detail", schema, table],
    queryFn: () => ipc.tableDetail(connection, schema, table),
  });
export const useSaved = () => useQuery({ queryKey: ["saved"], queryFn: ipc.saved });

export const findTable = (c: Catalog | undefined, schema?: string, table?: string) =>
  c?.schemas.find((s) => s.name === schema)?.tables.find((t) => t.name === table);
