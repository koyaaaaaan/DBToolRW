import * as XLSX from 'xlsx';
import {
  CellValue,
  ColumnMetaEntry,
  ConnectionFileEntry,
  DbKind,
  TableAccessFlag,
  TableMetaEntry,
  ColumnMetaKind,
} from '../types/db';
import { saveBytesFile } from '../services/api';

export function cellToPlainValue(val: CellValue): string | number | boolean | null {
  if (val === null || val === undefined) return null;
  if (typeof val === 'string' || typeof val === 'number' || typeof val === 'boolean') return val;
  if (val.__type === 'binary') return `*binary*(${val.size} bytes)`;
  if (val.__type === 'nested') return JSON.stringify(val.json);
  return String(val);
}

export function cellToDisplayString(val: CellValue): string {
  if (val === null || val === undefined) return 'NULL';
  if (typeof val === 'object') {
    if (val.__type === 'binary') return '*binary*';
    if (val.__type === 'nested') return JSON.stringify(val.json);
  }
  return String(val);
}

export function escapeCsvField(v: unknown): string {
  if (v === null || v === undefined) return '';
  const s = String(v);
  if (/[",\r\n]/.test(s)) {
    return `"${s.replace(/"/g, '""')}"`;
  }
  return s;
}

export function rowsToCsvString(headers: string[], rows: CellValue[][]): string {
  const lines = [headers.map(escapeCsvField).join(',')];
  for (const r of rows) {
    lines.push(r.map((c) => escapeCsvField(cellToPlainValue(c))).join(','));
  }
  // UTF-8 BOM for Excel compatibility across Japanese/Chinese/SEA locales
  return '\uFEFF' + lines.join('\r\n');
}

export async function exportTableData(
  baseName: string,
  headers: string[],
  rows: CellValue[][],
  format: 'csv' | 'xlsx'
): Promise<string | null> {
  if (format === 'csv') {
    const csv = rowsToCsvString(headers, rows);
    return saveBytesFile(`${baseName}.csv`, new TextEncoder().encode(csv));
  }
  const aoa = [headers, ...rows.map((r) => r.map(cellToPlainValue))];
  const ws = XLSX.utils.aoa_to_sheet(aoa);
  const wb = XLSX.utils.book_new();
  XLSX.utils.book_append_sheet(wb, ws, baseName.slice(0, 31) || 'Sheet1');
  const arr = XLSX.write(wb, { bookType: 'xlsx', type: 'array' });
  return saveBytesFile(`${baseName}.xlsx`, new Uint8Array(arr));
}

export async function exportBatchWorkbook(
  fileName: string,
  sheets: Array<{ name: string; headers: string[]; rows: CellValue[][] }>
): Promise<string | null> {
  const wb = XLSX.utils.book_new();
  sheets.forEach((s, idx) => {
    const aoa = [s.headers, ...s.rows.map((r) => r.map(cellToPlainValue))];
    const ws = XLSX.utils.aoa_to_sheet(aoa);
    const sheetName = (s.name || `Query_${idx + 1}`).replace(/[\\/?*[\]]/g, '_').slice(0, 31);
    XLSX.utils.book_append_sheet(wb, ws, sheetName);
  });
  const arr = XLSX.write(wb, { bookType: 'xlsx', type: 'array' });
  return saveBytesFile(`${fileName}.xlsx`, new Uint8Array(arr));
}

export function parseCsvText(text: string): { headers: string[]; rows: string[][] } {
  const clean = text.replace(/^\uFEFF/, '');
  const result: string[][] = [];
  let row: string[] = [];
  let field = '';
  let inQuotes = false;
  for (let i = 0; i < clean.length; i++) {
    const c = clean[i];
    const next = clean[i + 1];
    if (inQuotes) {
      if (c === '"' && next === '"') {
        field += '"';
        i++;
      } else if (c === '"') {
        inQuotes = false;
      } else {
        field += c;
      }
    } else if (c === '"') {
      inQuotes = true;
    } else if (c === ',') {
      row.push(field);
      field = '';
    } else if (c === '\r' && next === '\n') {
      row.push(field);
      result.push(row);
      row = [];
      field = '';
      i++;
    } else if (c === '\n') {
      row.push(field);
      result.push(row);
      row = [];
      field = '';
    } else {
      field += c;
    }
  }
  if (field.length > 0 || row.length > 0) {
    row.push(field);
    result.push(row);
  }
  const nonEmpty = result.filter((r) => r.some((x) => x.trim() !== ''));
  return { headers: nonEmpty[0] ?? [], rows: nonEmpty.slice(1) };
}

export function parseDataBuffer(
  fileName: string,
  buffer: ArrayBuffer
): { headers: string[]; rows: Array<Array<string | number | boolean | null>> } {
  if (fileName.toLowerCase().endsWith('.csv')) {
    const txt = new TextDecoder('utf-8').decode(buffer);
    return parseCsvText(txt);
  }
  const wb = XLSX.read(buffer, { type: 'array' });
  const ws = wb.Sheets[wb.SheetNames[0]];
  const aoa = XLSX.utils.sheet_to_json<Array<string | number | boolean | null>>(ws, {
    header: 1,
    defval: null,
  });
  const headers = (aoa[0] ?? []).map((h) => String(h ?? ''));
  return { headers, rows: aoa.slice(1) };
}

// ---------- Connection file & Metadata CSV helpers ----------
export function exportConnectionFileCsv(entries: ConnectionFileEntry[], name = 'connections'): Promise<string | null> {
  const headers = ['envName', 'dbKind', 'host', 'port', 'schema', 'filePath', 'extraJson'];
  const rows: CellValue[][] = entries.map((e) => [
    e.envName,
    e.dbKind,
    e.host,
    e.port,
    e.schema,
    e.filePath ?? '',
    e.extra ? JSON.stringify(e.extra) : '',
  ]);
  return exportTableData(name, headers, rows, 'csv');
}

export function parseConnectionFileText(text: string): ConnectionFileEntry[] {
  const trimmed = text.trim();
  if (trimmed.startsWith('[') || trimmed.startsWith('{')) {
    const parsed = JSON.parse(trimmed);
    const arr = Array.isArray(parsed) ? parsed : [parsed];
    return arr as ConnectionFileEntry[];
  }
  const { headers, rows } = parseCsvText(trimmed);
  const idx = (k: string) => headers.findIndex((h) => h.trim().toLowerCase() === k.toLowerCase());
  return rows.map((r) => {
    let extra: Record<string, string> | undefined;
    const rawExtra = r[idx('extraJson')];
    if (rawExtra) {
      try {
        extra = JSON.parse(rawExtra);
      } catch {
        extra = undefined;
      }
    }
    return {
      envName: r[idx('envName')] || 'ENV',
      dbKind: (r[idx('dbKind')] || 'mysql') as DbKind,
      host: r[idx('host')] || 'localhost',
      port: Number(r[idx('port')] || 0),
      schema: r[idx('schema')] || '',
      filePath: r[idx('filePath')] || undefined,
      extra,
    };
  });
}

export const TABLE_META_TEMPLATE: TableMetaEntry[] = [
  { envName: 'ALL', schema: 'main', tableName: 'legacy_temp_logs', flag: 'deprecated', note: 'Replaced by audit_logs_v2' },
  { envName: 'PROD', schema: 'main', tableName: 'orders', flag: 'high_load', note: 'Large table - use WHERE clause' },
  { envName: 'PROD', schema: 'main', tableName: 'users', flag: 'readonly', note: 'Editing restricted in PROD' },
  { envName: 'DEV', schema: 'main', tableName: 'users', flag: 'editable', note: 'Editable in DEV' },
];

export const COLUMN_META_TEMPLATE: ColumnMetaEntry[] = [
  { envName: 'ALL', schema: 'main', tableName: 'orders', columnName: 'user_id', kind: 'relation', value: 'users.id' },
  { envName: 'ALL', schema: 'main', tableName: 'orders', columnName: 'status', kind: 'enum_source', value: 'OrderStatusEnum (pending/paid/shipped/delivered/cancelled)' },
  { envName: 'ALL', schema: 'main', tableName: 'users', columnName: 'is_active', kind: 'config_value', value: '1=Active, 0=Disabled' },
  { envName: 'ALL', schema: 'main', tableName: 'legacy_temp_logs', columnName: 'message', kind: 'deprecated_unused', value: 'Unused since v2.0' },
];

export function exportTableMetaCsv(entries: TableMetaEntry[], name = 'table_meta'): Promise<string | null> {
  const headers = ['envName', 'schema', 'tableName', 'flag', 'note'];
  const rows: CellValue[][] = entries.map((e) => [e.envName, e.schema, e.tableName, e.flag, e.note]);
  return exportTableData(name, headers, rows, 'csv');
}

export function parseTableMetaCsv(text: string, overrideEnvName?: string): TableMetaEntry[] {
  const { headers, rows } = parseCsvText(text);
  const idx = (k: string) => headers.findIndex((h) => h.trim().toLowerCase() === k.toLowerCase());
  const validFlags: TableAccessFlag[] = ['editable', 'readonly', 'deprecated', 'high_load'];
  const normalizedOverride = overrideEnvName
    ? overrideEnvName.trim().toLowerCase() === 'all'
      ? 'ALL'
      : overrideEnvName.trim()
    : undefined;
  const envIdx = idx('envName');
  const schemaIdx = idx('schema');
  const tableIdx = idx('tableName');
  const flagIdx = idx('flag');
  const noteIdx = idx('note');
  if (tableIdx < 0) return [];
  return rows
    .filter((r) => r[tableIdx])
    .map((r) => {
      const f = (flagIdx >= 0 ? r[flagIdx] || 'editable' : 'editable').trim() as TableAccessFlag;
      const rowEnv = envIdx >= 0 ? (r[envIdx] || 'ALL').trim() : 'ALL';
      return {
        envName: normalizedOverride ?? rowEnv,
        schema: schemaIdx >= 0 ? (r[schemaIdx] || '').trim() : '',
        tableName: (r[tableIdx] || '').trim(),
        flag: validFlags.includes(f) ? f : 'editable',
        note: noteIdx >= 0 ? r[noteIdx] || '' : '',
      };
    });
}

export function exportColumnMetaCsv(entries: ColumnMetaEntry[], name = 'column_meta'): Promise<string | null> {
  const headers = ['envName', 'schema', 'tableName', 'columnName', 'kind', 'value'];
  const rows: CellValue[][] = entries.map((e) => [
    e.envName,
    e.schema,
    e.tableName,
    e.columnName,
    e.kind,
    e.value,
  ]);
  return exportTableData(name, headers, rows, 'csv');
}

export function parseColumnMetaCsv(text: string, overrideEnvName?: string): ColumnMetaEntry[] {
  const { headers, rows } = parseCsvText(text);
  const idx = (k: string) => headers.findIndex((h) => h.trim().toLowerCase() === k.toLowerCase());
  const validKinds: ColumnMetaKind[] = ['relation', 'config_value', 'enum_source', 'deprecated_unused'];
  const normalizedOverride = overrideEnvName
    ? overrideEnvName.trim().toLowerCase() === 'all'
      ? 'ALL'
      : overrideEnvName.trim()
    : undefined;
  const envIdx = idx('envName');
  const schemaIdx = idx('schema');
  const tableIdx = idx('tableName');
  const colIdx = idx('columnName');
  const kindIdx = idx('kind');
  const valueIdx = idx('value');
  if (tableIdx < 0 || colIdx < 0) return [];
  return rows
    .filter((r) => r[tableIdx] && r[colIdx])
    .map((r) => {
      const k = (kindIdx >= 0 ? r[kindIdx] || 'relation' : 'relation').trim() as ColumnMetaKind;
      const rowEnv = envIdx >= 0 ? (r[envIdx] || 'ALL').trim() : 'ALL';
      return {
        envName: normalizedOverride ?? rowEnv,
        schema: schemaIdx >= 0 ? (r[schemaIdx] || '').trim() : '',
        tableName: (r[tableIdx] || '').trim(),
        columnName: (r[colIdx] || '').trim(),
        kind: validKinds.includes(k) ? k : 'relation',
        value: valueIdx >= 0 ? r[valueIdx] || '' : '',
      };
    });
}
