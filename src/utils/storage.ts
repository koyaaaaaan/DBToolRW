import { ColumnMetaEntry, ConnectionProfile, TableMetaEntry } from '../types/db';
import { COLUMN_META_TEMPLATE, TABLE_META_TEMPLATE } from './dataIo';

const KEY_SAVED_CONNS = 'dbtoolrw.savedConnections.v1';
const KEY_TABLE_META = 'dbtoolrw.tableMeta.v1';
const KEY_COLUMN_META = 'dbtoolrw.columnMeta.v1';

export function loadSavedConnections(): ConnectionProfile[] {
  try {
    const raw = localStorage.getItem(KEY_SAVED_CONNS);
    return raw ? JSON.parse(raw) : [];
  } catch {
    return [];
  }
}

export function saveConnections(list: ConnectionProfile[]): void {
  localStorage.setItem(KEY_SAVED_CONNS, JSON.stringify(list));
}

export function upsertSavedConnection(profile: ConnectionProfile): ConnectionProfile[] {
  const list = loadSavedConnections();
  const idx = list.findIndex((c) => c.id === profile.id);
  const updated = { ...profile, lastUsedAt: new Date().toISOString() };
  if (idx >= 0) {
    list[idx] = updated;
  } else {
    list.unshift(updated);
  }
  saveConnections(list);
  return list;
}

export function deleteSavedConnection(id: string): ConnectionProfile[] {
  const list = loadSavedConnections().filter((c) => c.id !== id);
  saveConnections(list);
  return list;
}

export function loadTableMeta(): TableMetaEntry[] {
  try {
    const raw = localStorage.getItem(KEY_TABLE_META);
    return raw ? JSON.parse(raw) : TABLE_META_TEMPLATE;
  } catch {
    return TABLE_META_TEMPLATE;
  }
}

export function saveTableMeta(entries: TableMetaEntry[]): void {
  localStorage.setItem(KEY_TABLE_META, JSON.stringify(entries));
}

export function loadColumnMeta(): ColumnMetaEntry[] {
  try {
    const raw = localStorage.getItem(KEY_COLUMN_META);
    return raw ? JSON.parse(raw) : COLUMN_META_TEMPLATE;
  } catch {
    return COLUMN_META_TEMPLATE;
  }
}

export function saveColumnMeta(entries: ColumnMetaEntry[]): void {
  localStorage.setItem(KEY_COLUMN_META, JSON.stringify(entries));
}
