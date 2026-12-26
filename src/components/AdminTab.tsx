import React, { useState } from 'react';
import { Download, Plus, Trash2, Upload } from 'lucide-react';
import {
  ColumnMetaEntry,
  ColumnMetaKind,
  ConnectionFileEntry,
  ConnectionProfile,
  LanguageCode,
  TableAccessFlag,
  TableMetaEntry,
} from '../types/db';
import { t } from '../i18n';
import {
  COLUMN_META_TEMPLATE,
  TABLE_META_TEMPLATE,
  exportColumnMetaCsv,
  exportConnectionFileCsv,
  exportTableMetaCsv,
  parseColumnMetaCsv,
  parseTableMetaCsv,
} from '../utils/dataIo';

interface AdminTabProps {
  language: LanguageCode;
  savedConnections: ConnectionProfile[];
  tableMeta: TableMetaEntry[];
  columnMeta: ColumnMetaEntry[];
  onUpdateTableMeta: (entries: TableMetaEntry[]) => void;
  onUpdateColumnMeta: (entries: ColumnMetaEntry[]) => void;
}

const CONN_TEMPLATE: ConnectionFileEntry[] = [
  { envName: 'DEV', dbKind: 'mysql', host: 'dev-db.internal', port: 3306, schema: 'app_dev' },
  { envName: 'PROD', dbKind: 'postgresql', host: 'prod-db.internal', port: 5432, schema: 'public', extra: { database: 'app_prod' } },
  { envName: 'LOCAL_SQLITE', dbKind: 'sqlite', host: 'localhost', port: 0, schema: 'main', filePath: 'C:/data/sample.db' },
];

export const AdminTab: React.FC<AdminTabProps> = ({
  language,
  savedConnections,
  tableMeta,
  columnMeta,
  onUpdateTableMeta,
  onUpdateColumnMeta,
}) => {
  const [notice, setNotice] = useState<string | null>(null);

  const handleImportTableMeta = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    const parsed = parseTableMetaCsv(text);
    onUpdateTableMeta(parsed);
    setNotice(`Imported ${parsed.length} table meta rows from ${file.name}`);
  };

  const handleImportColumnMeta = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const text = await file.text();
    const parsed = parseColumnMetaCsv(text);
    onUpdateColumnMeta(parsed);
    setNotice(`Imported ${parsed.length} column meta rows from ${file.name}`);
  };

  return (
    <div style={{ flex: 1, overflow: 'auto', padding: 18 }}>
      {notice && (
        <div
          style={{
            marginBottom: 12,
            padding: '8px 12px',
            borderRadius: 6,
            background: 'rgba(34,197,94,0.14)',
            border: '1px solid rgba(34,197,94,0.4)',
            color: '#86efac',
          }}
        >
          {notice}
        </div>
      )}

      {/* 1. Connection config file */}
      <section className="admin-section">
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 10 }}>
          <div>
            <h3 style={{ margin: 0, fontSize: 15 }}>{t(language, 'adminConnFile')}</h3>
            <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
              Export template or current saved connection entries as CSV (without credentials).
            </div>
          </div>
          <div style={{ display: 'flex', gap: 8 }}>
            <button className="btn" onClick={() => exportConnectionFileCsv(CONN_TEMPLATE, 'connection_template')}>
              <Download size={14} /> {t(language, 'exportTemplate')}
            </button>
            <button
              className="btn btn-primary"
              onClick={() =>
                exportConnectionFileCsv(
                  savedConnections.map((c) => ({
                    envName: c.envName,
                    dbKind: c.dbKind,
                    host: c.host,
                    port: c.port,
                    schema: c.schema,
                    filePath: c.filePath,
                    extra: c.extra,
                  })),
                  'connections_current'
                )
              }
            >
              <Download size={14} /> {t(language, 'exportCurrent')}
            </button>
          </div>
        </div>
      </section>

      {/* 2. Table Additional Meta */}
      <section className="admin-section">
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 10, flexWrap: 'wrap', gap: 8 }}>
          <div>
            <h3 style={{ margin: 0, fontSize: 15 }}>{t(language, 'adminTableMeta')}</h3>
            <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
              Per environment (or ALL): editable / readonly / deprecated (strikethrough) / high_load
            </div>
          </div>
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <button className="btn" onClick={() => exportTableMetaCsv(TABLE_META_TEMPLATE, 'table_meta_template')}>
              <Download size={14} /> {t(language, 'exportTemplate')}
            </button>
            <button className="btn" onClick={() => exportTableMetaCsv(tableMeta, 'table_meta_current')}>
              <Download size={14} /> {t(language, 'exportCurrent')}
            </button>
            <label className="btn btn-primary" style={{ cursor: 'pointer' }}>
              <Upload size={14} /> {t(language, 'importCsv')}
              <input type="file" accept=".csv" hidden onChange={handleImportTableMeta} />
            </label>
            <button
              className="btn"
              onClick={() =>
                onUpdateTableMeta([
                  ...tableMeta,
                  { envName: 'ALL', schema: 'main', tableName: '', flag: 'readonly', note: '' },
                ])
              }
            >
              <Plus size={14} /> {t(language, 'addRow')}
            </button>
          </div>
        </div>

        <div style={{ overflow: 'auto', maxHeight: 260 }}>
          <table className="data-grid" style={{ width: '100%' }}>
            <thead>
              <tr>
                <th>{t(language, 'envName')}</th>
                <th>{t(language, 'schema')}</th>
                <th>Table</th>
                <th>Flag</th>
                <th>Note</th>
                <th style={{ width: 48 }}></th>
              </tr>
            </thead>
            <tbody>
              {tableMeta.map((row, idx) => (
                <tr key={idx}>
                  <td>
                    <input
                      className="input"
                      style={{ width: 100, padding: '2px 5px' }}
                      value={row.envName}
                      onChange={(e) => {
                        const next = [...tableMeta];
                        next[idx] = { ...row, envName: e.target.value };
                        onUpdateTableMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: 100, padding: '2px 5px' }}
                      value={row.schema}
                      onChange={(e) => {
                        const next = [...tableMeta];
                        next[idx] = { ...row, schema: e.target.value };
                        onUpdateTableMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: 160, padding: '2px 5px' }}
                      value={row.tableName}
                      onChange={(e) => {
                        const next = [...tableMeta];
                        next[idx] = { ...row, tableName: e.target.value };
                        onUpdateTableMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <select
                      className="select"
                      style={{ padding: '2px 5px' }}
                      value={row.flag}
                      onChange={(e) => {
                        const next = [...tableMeta];
                        next[idx] = { ...row, flag: e.target.value as TableAccessFlag };
                        onUpdateTableMeta(next);
                      }}
                    >
                      <option value="editable">{t(language, 'flagEditable')}</option>
                      <option value="readonly">{t(language, 'flagReadonly')}</option>
                      <option value="deprecated">{t(language, 'flagDeprecated')}</option>
                      <option value="high_load">{t(language, 'flagHighLoad')}</option>
                    </select>
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: '100%', padding: '2px 5px' }}
                      value={row.note}
                      onChange={(e) => {
                        const next = [...tableMeta];
                        next[idx] = { ...row, note: e.target.value };
                        onUpdateTableMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <button
                      className="btn btn-sm btn-danger"
                      onClick={() => onUpdateTableMeta(tableMeta.filter((_, i) => i !== idx))}
                    >
                      <Trash2 size={12} />
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>

      {/* 3. Column Additional Meta */}
      <section className="admin-section">
        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 10, flexWrap: 'wrap', gap: 8 }}>
          <div>
            <h3 style={{ margin: 0, fontSize: 15 }}>{t(language, 'adminColumnMeta')}</h3>
            <div style={{ fontSize: 12, color: 'var(--text-secondary)', marginTop: 2 }}>
              1: relation / 2: config_value / 3: enum_source / 4: deprecated_unused (shown in Table Layout dialog)
            </div>
          </div>
          <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
            <button className="btn" onClick={() => exportColumnMetaCsv(COLUMN_META_TEMPLATE, 'column_meta_template')}>
              <Download size={14} /> {t(language, 'exportTemplate')}
            </button>
            <button className="btn" onClick={() => exportColumnMetaCsv(columnMeta, 'column_meta_current')}>
              <Download size={14} /> {t(language, 'exportCurrent')}
            </button>
            <label className="btn btn-primary" style={{ cursor: 'pointer' }}>
              <Upload size={14} /> {t(language, 'importCsv')}
              <input type="file" accept=".csv" hidden onChange={handleImportColumnMeta} />
            </label>
            <button
              className="btn"
              onClick={() =>
                onUpdateColumnMeta([
                  ...columnMeta,
                  { envName: 'ALL', schema: 'main', tableName: '', columnName: '', kind: 'relation', value: '' },
                ])
              }
            >
              <Plus size={14} /> {t(language, 'addRow')}
            </button>
          </div>
        </div>

        <div style={{ overflow: 'auto', maxHeight: 280 }}>
          <table className="data-grid" style={{ width: '100%' }}>
            <thead>
              <tr>
                <th>{t(language, 'envName')}</th>
                <th>{t(language, 'schema')}</th>
                <th>Table</th>
                <th>Column</th>
                <th>Kind</th>
                <th>Value</th>
                <th style={{ width: 48 }}></th>
              </tr>
            </thead>
            <tbody>
              {columnMeta.map((row, idx) => (
                <tr key={idx}>
                  <td>
                    <input
                      className="input"
                      style={{ width: 85, padding: '2px 5px' }}
                      value={row.envName}
                      onChange={(e) => {
                        const next = [...columnMeta];
                        next[idx] = { ...row, envName: e.target.value };
                        onUpdateColumnMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: 85, padding: '2px 5px' }}
                      value={row.schema}
                      onChange={(e) => {
                        const next = [...columnMeta];
                        next[idx] = { ...row, schema: e.target.value };
                        onUpdateColumnMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: 130, padding: '2px 5px' }}
                      value={row.tableName}
                      onChange={(e) => {
                        const next = [...columnMeta];
                        next[idx] = { ...row, tableName: e.target.value };
                        onUpdateColumnMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: 120, padding: '2px 5px' }}
                      value={row.columnName}
                      onChange={(e) => {
                        const next = [...columnMeta];
                        next[idx] = { ...row, columnName: e.target.value };
                        onUpdateColumnMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <select
                      className="select"
                      style={{ padding: '2px 5px' }}
                      value={row.kind}
                      onChange={(e) => {
                        const next = [...columnMeta];
                        next[idx] = { ...row, kind: e.target.value as ColumnMetaKind };
                        onUpdateColumnMeta(next);
                      }}
                    >
                      <option value="relation">{t(language, 'metaRelation')}</option>
                      <option value="config_value">{t(language, 'metaConfigValue')}</option>
                      <option value="enum_source">{t(language, 'metaEnumSource')}</option>
                      <option value="deprecated_unused">{t(language, 'metaDeprecatedUnused')}</option>
                    </select>
                  </td>
                  <td>
                    <input
                      className="input"
                      style={{ width: '100%', padding: '2px 5px' }}
                      value={row.value}
                      onChange={(e) => {
                        const next = [...columnMeta];
                        next[idx] = { ...row, value: e.target.value };
                        onUpdateColumnMeta(next);
                      }}
                    />
                  </td>
                  <td>
                    <button
                      className="btn btn-sm btn-danger"
                      onClick={() => onUpdateColumnMeta(columnMeta.filter((_, i) => i !== idx))}
                    >
                      <Trash2 size={12} />
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </section>
    </div>
  );
};
