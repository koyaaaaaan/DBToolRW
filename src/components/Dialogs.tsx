import React, { useState } from 'react';
import { X } from 'lucide-react';
import {
  BatchExecutionResult,
  ColumnMetaEntry,
  LanguageCode,
  TableLayout,
} from '../types/db';
import { t } from '../i18n';

export const TableLayoutDialog: React.FC<{
  language: LanguageCode;
  layout: TableLayout;
  envName: string;
  columnMeta: ColumnMetaEntry[];
  onClose: () => void;
}> = ({ language, layout, envName, columnMeta, onClose }) => {
  const [tab, setTab] = useState<'columns' | 'indexes' | 'ddl'>('columns');

  const getColMeta = (colName: string) =>
    columnMeta.filter(
      (m) =>
        (m.envName.toUpperCase() === 'ALL' ||
          m.envName.toUpperCase() === envName.toUpperCase()) &&
        (!m.schema || m.schema === layout.schema) &&
        m.tableName === layout.tableName &&
        m.columnName === colName
    );

  const kindLabel = (kind: ColumnMetaEntry['kind']) => {
    switch (kind) {
      case 'relation': return t(language, 'metaRelation');
      case 'config_value': return t(language, 'metaConfigValue');
      case 'enum_source': return t(language, 'metaEnumSource');
      case 'deprecated_unused': return t(language, 'metaDeprecatedUnused');
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-box" style={{ maxWidth: 920 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <span>
            {t(language, 'tableLayout')}: {layout.schema ? `${layout.schema}.` : ''}
            {layout.tableName}
          </span>
          <button className="btn btn-sm" onClick={onClose}>
            <X size={14} />
          </button>
        </div>
        <div style={{ display: 'flex', gap: 6, padding: '8px 16px 0', borderBottom: '1px solid var(--border)' }}>
          <button className={`sql-tab ${tab === 'columns' ? 'active' : ''}`} onClick={() => setTab('columns')}>
            {t(language, 'layoutColumns')} ({layout.columns.length})
          </button>
          <button className={`sql-tab ${tab === 'indexes' ? 'active' : ''}`} onClick={() => setTab('indexes')}>
            {t(language, 'layoutIndexes')} ({layout.indexes.length})
          </button>
          <button className={`sql-tab ${tab === 'ddl' ? 'active' : ''}`} onClick={() => setTab('ddl')}>
            {t(language, 'layoutCreateSql')}
          </button>
        </div>
        <div className="modal-body">
          {tab === 'columns' && (
            <table className="data-grid" style={{ width: '100%' }}>
              <thead>
                <tr>
                  <th>{t(language, 'colName')}</th>
                  <th>{t(language, 'colType')}</th>
                  <th>{t(language, 'colPk')}</th>
                  <th>{t(language, 'colNullable')}</th>
                  <th>{t(language, 'colDefault')}</th>
                  <th>{t(language, 'colComment')}</th>
                  <th>{t(language, 'colMeta')}</th>
                </tr>
              </thead>
              <tbody>
                {layout.columns.map((c) => {
                  const metas = getColMeta(c.name);
                  return (
                    <tr key={c.name}>
                      <td style={{ fontWeight: 600 }}>{c.name}</td>
                      <td>{c.dataType}</td>
                      <td>{c.isPrimaryKey ? <span className="badge badge-amber">PK</span> : ''}</td>
                      <td>{c.nullable ? 'YES' : 'NO'}</td>
                      <td>{c.defaultValue ?? ''}</td>
                      <td>{c.comment ?? ''}</td>
                      <td style={{ whiteSpace: 'normal', maxWidth: 320 }}>
                        {metas.map((m, i) => (
                          <div key={i} style={{ marginBottom: 2 }}>
                            <span
                              className={`badge ${
                                m.kind === 'deprecated_unused'
                                  ? 'badge-red'
                                  : m.kind === 'relation'
                                    ? 'badge-blue'
                                    : m.kind === 'enum_source'
                                      ? 'badge-green'
                                      : 'badge-amber'
                              }`}
                              style={{ marginRight: 5 }}
                            >
                              {kindLabel(m.kind)}
                            </span>
                            <span>{m.value}</span>
                          </div>
                        ))}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
          {tab === 'indexes' && (
            <table className="data-grid" style={{ width: '100%' }}>
              <thead>
                <tr>
                  <th>{t(language, 'idxName')}</th>
                  <th>{t(language, 'idxUnique')}</th>
                  <th>{t(language, 'idxType')}</th>
                  <th>{t(language, 'idxColumns')}</th>
                </tr>
              </thead>
              <tbody>
                {layout.indexes.map((idx) => (
                  <tr key={idx.name}>
                    <td>{idx.name}</td>
                    <td>{idx.unique ? 'UNIQUE' : 'NO'}</td>
                    <td>{idx.indexType ?? ''}</td>
                    <td>{idx.columns.join(', ') || idx.definition || ''}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {tab === 'ddl' && (
            <pre
              style={{
                margin: 0,
                background: 'var(--bg-input)',
                border: '1px solid var(--border)',
                padding: 12,
                borderRadius: 6,
                fontFamily: 'var(--font-mono)',
                fontSize: 12,
                whiteSpace: 'pre-wrap',
              }}
            >
              {layout.createSql}
            </pre>
          )}
        </div>
        <div className="modal-footer">
          <button className="btn" onClick={onClose}>
            {t(language, 'close')}
          </button>
        </div>
      </div>
    </div>
  );
};

export const BatchResultDialog: React.FC<{
  language: LanguageCode;
  batch: BatchExecutionResult;
  onCommit: () => void;
  onRollback: () => void;
}> = ({ language, batch, onCommit, onRollback }) => (
  <div className="modal-backdrop">
    <div className="modal-box" style={{ maxWidth: 820 }}>
      <div className="modal-header">
        <span>{t(language, 'batchResultTitle')}</span>
        <span className={`badge ${batch.hasErrors ? 'badge-red' : 'badge-green'}`}>
          {t(language, 'statusAffected', { count: batch.totalAffected })}
        </span>
      </div>
      <div className="modal-body">
        <table className="data-grid" style={{ width: '100%' }}>
          <thead>
            <tr>
              <th>#</th>
              <th>Status</th>
              <th>SQL</th>
              <th>Affected</th>
              <th>Message</th>
              <th>ms</th>
            </tr>
          </thead>
          <tbody>
            {batch.results.map((r) => (
              <tr key={r.index}>
                <td>{r.index}</td>
                <td>
                  <span
                    className={`badge ${
                      r.status === 'executed'
                        ? 'badge-green'
                        : r.status === 'skipped_select'
                          ? 'badge-gray'
                          : 'badge-red'
                    }`}
                  >
                    {r.status === 'executed'
                      ? t(language, 'batchExecuted')
                      : r.status === 'skipped_select'
                        ? t(language, 'batchSkippedSelect')
                        : t(language, 'batchError')}
                  </span>
                </td>
                <td style={{ maxWidth: 280 }}>{r.sql}</td>
                <td>{r.affectedRows}</td>
                <td style={{ maxWidth: 240 }}>{r.message}</td>
                <td>{r.executionMs}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="modal-footer">
        <button className="btn btn-danger" onClick={onRollback}>
          {t(language, 'rollback')}
        </button>
        <button className="btn btn-success" onClick={onCommit}>
          {t(language, 'commit')}
        </button>
      </div>
    </div>
  </div>
);

export const NestedValueDialog: React.FC<{
  language: LanguageCode;
  colName: string;
  initialJson: unknown;
  isReadonly: boolean;
  onSave: (parsed: unknown) => void;
  onClose: () => void;
}> = ({ language, colName, initialJson, isReadonly, onSave, onClose }) => {
  const [text, setText] = useState(() => JSON.stringify(initialJson, null, 2));
  const [err, setErr] = useState<string | null>(null);

  const handleSave = () => {
    try {
      const parsed = JSON.parse(text);
      onSave(parsed);
    } catch (e) {
      setErr(String(e));
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-box" style={{ maxWidth: 680 }} onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <span>
            {t(language, 'nestedViewerTitle')} — {colName}
          </span>
          <button className="btn btn-sm" onClick={onClose}>
            <X size={14} />
          </button>
        </div>
        <div className="modal-body">
          <textarea
            className="input"
            readOnly={isReadonly}
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              setErr(null);
            }}
            style={{ width: '100%', height: 340, fontFamily: 'var(--font-mono)', fontSize: 12 }}
          />
          {err && <div style={{ color: '#fca5a5', marginTop: 8 }}>{err}</div>}
        </div>
        <div className="modal-footer">
          <button className="btn" onClick={onClose}>
            {t(language, 'close')}
          </button>
          {!isReadonly && (
            <button className="btn btn-primary" onClick={handleSave}>
              {t(language, 'apply')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
};
