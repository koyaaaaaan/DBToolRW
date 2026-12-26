import { format as formatSqlLib } from 'sql-formatter';
import { CellValue, ColumnDef, DbKind } from '../types/db';

export function wildcardMatch(target: string, pattern: string): boolean {
  const trimmed = pattern.trim();
  if (!trimmed) return true;
  if (!trimmed.includes('*')) {
    return target.toLowerCase().includes(trimmed.toLowerCase());
  }
  const escaped = trimmed.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*');
  return new RegExp(`^${escaped}$`, 'i').test(target);
}

export function splitSqlStatements(script: string): string[] {
  const out: string[] = [];
  let buf = '';
  let inSingle = false;
  let inDouble = false;
  let inBacktick = false;
  for (let i = 0; i < script.length; i++) {
    const c = script[i];
    if (c === "'" && !inDouble && !inBacktick) inSingle = !inSingle;
    else if (c === '"' && !inSingle && !inBacktick) inDouble = !inDouble;
    else if (c === '`' && !inSingle && !inDouble) inBacktick = !inBacktick;
    else if (c === ';' && !inSingle && !inDouble && !inBacktick) {
      if (buf.trim()) out.push(buf.trim());
      buf = '';
      continue;
    }
    buf += c;
  }
  if (buf.trim()) out.push(buf.trim());
  return out;
}

export function formatSqlQuery(sql: string, dbKind: DbKind): string {
  try {
    const langMap: Partial<Record<DbKind, 'sql' | 'mysql' | 'mariadb' | 'postgresql' | 'sqlite' | 'tsql'>> = {
      mysql: 'mysql',
      mariadb: 'mariadb',
      postgresql: 'postgresql',
      sqlite: 'sqlite',
      mssql: 'tsql',
      duckdb: 'sql',
    };
    const language = langMap[dbKind];
    if (!language) {
      // Pretty-print JSON for MongoDB / Elasticsearch / DynamoDB
      const parsed = JSON.parse(sql);
      return JSON.stringify(parsed, null, 2);
    }
    return formatSqlLib(sql, { language, tabWidth: 2, keywordCase: 'upper' });
  } catch {
    return sql;
  }
}

export function isSingleTableQuery(sql: string, sourceTable?: string): boolean {
  if (!sourceTable) return false;
  const stmts = splitSqlStatements(sql);
  if (stmts.length !== 1) return false;
  if (/\bJOIN\b/i.test(stmts[0])) return false;
  return /\bFROM\s+/i.test(stmts[0]);
}

function sqlLiteral(val: CellValue): string {
  if (val === null || val === undefined) return 'NULL';
  if (typeof val === 'number') return String(val);
  if (typeof val === 'boolean') return val ? '1' : '0';
  if (typeof val === 'object') {
    if (val.__type === 'binary') return 'NULL';
    return `'${JSON.stringify(val.json).replace(/'/g, "''")}'`;
  }
  return `'${String(val).replace(/'/g, "''")}'`;
}

export function buildWhereSnippet(
  columns: ColumnDef[],
  rows: CellValue[][],
  selectedCells: Array<{ row: number; col: number }>
): string {
  if (selectedCells.length === 0) return '';
  const byCol = new Map<number, CellValue[]>();
  for (const cell of selectedCells) {
    const val = rows[cell.row]?.[cell.col] ?? null;
    const list = byCol.get(cell.col) ?? [];
    list.push(val);
    byCol.set(cell.col, list);
  }
  const parts: string[] = [];
  for (const [colIdx, vals] of byCol.entries()) {
    const colName = columns[colIdx]?.name ?? `col_${colIdx}`;
    const uniqueLits = Array.from(new Set(vals.map(sqlLiteral)));
    if (uniqueLits.length === 1) {
      parts.push(uniqueLits[0] === 'NULL' ? `${colName} IS NULL` : `${colName} = ${uniqueLits[0]}`);
    } else {
      const nonNull = uniqueLits.filter((v) => v !== 'NULL');
      const hasNull = uniqueLits.includes('NULL');
      const conds: string[] = [];
      if (nonNull.length > 0) conds.push(`${colName} IN (${nonNull.join(', ')})`);
      if (hasNull) conds.push(`${colName} IS NULL`);
      parts.push(conds.length > 1 ? `(${conds.join(' OR ')})` : conds[0]);
    }
  }
  return `WHERE ${parts.join(' AND ')}`;
}

export function appendWhereToSql(sql: string, whereSnippet: string): string {
  if (!whereSnippet) return sql;
  const trimmed = sql.trim().replace(/;+\s*$/, '');
  const limitMatch = trimmed.match(/(\bLIMIT\s+\d+(?:\s+OFFSET\s+\d+)?)\s*$/i);
  const body = limitMatch ? trimmed.slice(0, limitMatch.index).trim() : trimmed;
  const tail = limitMatch ? ` ${limitMatch[1]}` : '';
  if (/\bWHERE\b/i.test(body)) {
    const extra = whereSnippet.replace(/^WHERE\s+/i, '');
    return `${body} AND ${extra}${tail};`;
  }
  return `${body}\n${whereSnippet}${tail};`;
}
