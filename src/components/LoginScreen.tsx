import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  Database,
  Download,
  FileJson,
  FolderOpen,
  Globe,
  Plus,
  Sparkles,
  Trash2,
} from 'lucide-react';
import { DB_SPECS, DB_SPEC_MAP } from '../constants/databases';
import { LANGUAGE_OPTIONS, t } from '../i18n';
import {
  ConnectionFileEntry,
  ConnectionProfile,
  DbKind,
  LanguageCode,
} from '../types/db';
import {
  createSampleSqliteDb,
  createSqliteDb,
  fetchUrlText,
  isTauri,
  pickOpenSqlitePath,
  pickSaveSqlitePath,
} from '../services/api';
import { parseConnectionFileText } from '../utils/dataIo';

interface LoginScreenProps {
  language: LanguageCode;
  onChangeLanguage: (lang: LanguageCode) => void;
  savedConnections: ConnectionProfile[];
  initialConnectionEntries?: ConnectionFileEntry[];
  onDeleteSaved: (id: string) => void;
  onConnect: (profile: ConnectionProfile) => Promise<void>;
  allowUrlDownload: boolean;
}

export const LoginScreen: React.FC<LoginScreenProps> = ({
  language,
  onChangeLanguage,
  savedConnections,
  initialConnectionEntries,
  onDeleteSaved,
  onConnect,
  allowUrlDownload,
}) => {
  const hasInitialEntries = Boolean(initialConnectionEntries && initialConnectionEntries.length > 0);
  const hasAutoLoadedRef = useRef(hasInitialEntries);
  const [mode, setMode] = useState<'manual' | 'file'>(() => (hasInitialEntries ? 'file' : 'manual'));
  const [dbKind, setDbKind] = useState<DbKind>('sqlite');
  const [envName, setEnvName] = useState('LOCAL');
  const [host, setHost] = useState('127.0.0.1');
  const [port, setPort] = useState(0);
  const [schema, setSchema] = useState('main');
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [filePath, setFilePath] = useState('');
  const [extraDb, setExtraDb] = useState('');

  // Connection file mode
  const [fileEntries, setFileEntries] = useState<ConnectionFileEntry[]>(
    () => initialConnectionEntries ?? []
  );
  const [selectedEnvIdx, setSelectedEnvIdx] = useState(0);
  const [fileUrl, setFileUrl] = useState('');
  const [fileUsername, setFileUsername] = useState('');
  const [filePassword, setFilePassword] = useState('');

  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(() =>
    hasInitialEntries && initialConnectionEntries
      ? `Loaded ${initialConnectionEntries.length} environment(s) from connections.csv`
      : null
  );

  useEffect(() => {
    if (
      !hasAutoLoadedRef.current &&
      initialConnectionEntries &&
      initialConnectionEntries.length > 0
    ) {
      hasAutoLoadedRef.current = true;
      setFileEntries(initialConnectionEntries);
      setSelectedEnvIdx(0);
      setMode('file');
      setNotice(
        `Loaded ${initialConnectionEntries.length} environment(s) from connections.csv`
      );
    }
  }, [initialConnectionEntries]);

  const spec = useMemo(() => DB_SPEC_MAP[dbKind], [dbKind]);

  const handleDbKindChange = (kind: DbKind) => {
    setDbKind(kind);
    const s = DB_SPEC_MAP[kind];
    setPort(s.defaultPort);
    setSchema(s.defaultSchema);
    setError(null);
  };

  const applySaved = (conn: ConnectionProfile) => {
    setMode('manual');
    setDbKind(conn.dbKind);
    setEnvName(conn.envName);
    setHost(conn.host);
    setPort(conn.port);
    setSchema(conn.schema);
    setUsername(conn.username);
    setPassword(conn.password ?? '');
    setFilePath(conn.filePath ?? '');
    setExtraDb(conn.extra?.database ?? '');
    setError(null);
  };

  const handleBrowseSqlite = async () => {
    const p = await pickOpenSqlitePath();
    if (p) setFilePath(p);
  };

  const handleCreateNewSqlite = async () => {
    try {
      setError(null);
      const p = await pickSaveSqlitePath('new_database.db');
      if (!p) return;
      await createSqliteDb(p);
      setFilePath(p);
      setNotice(`Created: ${p}`);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleCreateSampleSqlite = async () => {
    try {
      setError(null);
      const p = await pickSaveSqlitePath('dbtoolrw_sample.db');
      if (!p) return;
      await createSampleSqliteDb(p);
      setFilePath(p);
      setEnvName('DEV');
      setNotice(`Sample DB created (users, products, 1250 orders, binary attachments): ${p}`);
    } catch (e) {
      setError(String(e));
    }
  };

  const handleLocalFileChange = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      setError(null);
      const txt = await file.text();
      const parsed = parseConnectionFileText(txt);
      if (parsed.length === 0) throw new Error('No connection entries found in file.');
      setFileEntries(parsed);
      setSelectedEnvIdx(0);
      setNotice(`Loaded ${parsed.length} environment(s) from ${file.name}`);
    } catch (err) {
      setError(String(err));
    }
  };

  const handleDownloadFromUrl = async () => {
    if (!fileUrl.trim()) return;
    try {
      setLoading(true);
      setError(null);
      const txt = await fetchUrlText(fileUrl.trim());
      const parsed = parseConnectionFileText(txt);
      if (parsed.length === 0) throw new Error('No connection entries found at URL.');
      setFileEntries(parsed);
      setSelectedEnvIdx(0);
      setNotice(`Downloaded ${parsed.length} environment(s).`);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    setLoading(true);
    try {
      if (mode === 'manual') {
        const id = `${dbKind}:${envName}:${spec.needsFile ? filePath : `${host}:${port}`}:${schema}:${username}`;
        const profile: ConnectionProfile = {
          id,
          envName: envName.trim() || 'DEFAULT',
          dbKind,
          host: host.trim() || 'localhost',
          port: Number(port) || spec.defaultPort,
          schema: schema.trim(),
          username: username.trim(),
          password,
          filePath: spec.needsFile ? filePath.trim() : undefined,
          extra: extraDb.trim() ? { database: extraDb.trim() } : undefined,
          source: 'manual',
        };
        await onConnect(profile);
      } else {
        const entry = fileEntries[selectedEnvIdx];
        if (!entry) throw new Error('Please load a connection file first.');
        const id = `file:${entry.dbKind}:${entry.envName}:${entry.host}:${entry.port}:${entry.schema}:${fileUsername}`;
        const profile: ConnectionProfile = {
          id,
          envName: entry.envName,
          dbKind: entry.dbKind,
          host: entry.host,
          port: entry.port,
          schema: entry.schema,
          username: fileUsername.trim(),
          password: filePassword,
          filePath: entry.filePath,
          extra: entry.extra,
          source: 'file',
        };
        await onConnect(profile);
      }
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="login-shell">
      <aside className="login-sidebar">
        <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
          <div
            style={{
              width: 34,
              height: 34,
              borderRadius: 8,
              background: 'linear-gradient(135deg, #2563eb, #0ea5e9)',
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'center',
            }}
          >
            <Database size={18} color="#fff" />
          </div>
          <div>
            <div style={{ fontWeight: 700, fontSize: 16 }}>DBToolRW</div>
            <div style={{ fontSize: 11, color: 'var(--text-muted)' }}>Multi-DB Desktop Client</div>
          </div>
        </div>

        <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginTop: 4 }}>
          <Globe size={14} color="var(--text-secondary)" />
          <select
            className="select"
            style={{ flex: 1, padding: '4px 8px' }}
            value={language}
            onChange={(e) => onChangeLanguage(e.target.value as LanguageCode)}
          >
            {LANGUAGE_OPTIONS.map((l) => (
              <option key={l.code} value={l.code}>
                {l.nativeName} ({l.label})
              </option>
            ))}
          </select>
        </div>

        <div style={{ borderTop: '1px solid var(--border)', paddingTop: 10, fontSize: 11, fontWeight: 600, color: 'var(--text-secondary)' }}>
          {t(language, 'savedConnections')} ({savedConnections.length})
        </div>
        <div style={{ flex: 1, overflow: 'auto', display: 'flex', flexDirection: 'column', gap: 8 }}>
          {savedConnections.length === 0 ? (
            <div style={{ color: 'var(--text-muted)', fontSize: 12 }}>
              {t(language, 'noSavedConnections')}
            </div>
          ) : (
            savedConnections.map((c) => (
              <div key={c.id} className="saved-conn-item" onClick={() => applySaved(c)}>
                <div style={{ minWidth: 0 }}>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 6, marginBottom: 3 }}>
                    <span className="badge badge-blue">{c.envName}</span>
                    <span className="badge badge-gray">{c.dbKind}</span>
                  </div>
                  <div style={{ fontSize: 12, fontWeight: 600, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                    {c.filePath ? c.filePath.split(/[\\/]/).pop() : `${c.host}:${c.port}`}
                  </div>
                  <div style={{ fontSize: 11, color: 'var(--text-muted)' }}>
                    {c.schema || '-'} {c.username ? `/ ${c.username}` : ''}
                  </div>
                </div>
                <button
                  type="button"
                  className="btn btn-sm btn-danger"
                  title={t(language, 'deleteConnection')}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    onDeleteSaved(c.id);
                  }}
                >
                  <Trash2 size={12} />
                </button>
              </div>
            ))
          )}
        </div>
      </aside>

      <main className="login-main">
        <form className="login-card" onSubmit={handleSubmit}>
          <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 16 }}>
            <h2 style={{ margin: 0, fontSize: 18 }}>{t(language, 'login')}</h2>
            {!isTauri() && <span className="badge badge-amber">BROWSER DEMO</span>}
          </div>

          {!isTauri() && (
            <div
              style={{
                padding: '8px 10px',
                borderRadius: 6,
                background: 'rgba(245, 158, 11, 0.12)',
                border: '1px solid rgba(245, 158, 11, 0.35)',
                color: '#fcd34d',
                fontSize: 12,
                marginBottom: 14,
              }}
            >
              {t(language, 'demoNotice')}
            </div>
          )}

          <div style={{ display: 'flex', gap: 8, marginBottom: 16 }}>
            <button
              type="button"
              className={`btn ${mode === 'manual' ? 'btn-primary' : ''}`}
              onClick={() => setMode('manual')}
            >
              <Database size={14} /> {t(language, 'manualConnection')}
            </button>
            <button
              type="button"
              className={`btn ${mode === 'file' ? 'btn-primary' : ''}`}
              onClick={() => setMode('file')}
            >
              <FileJson size={14} /> {t(language, 'fileConnection')}
            </button>
          </div>

          {mode === 'manual' ? (
            <div className="form-grid">
              <div className="field">
                <label>{t(language, 'envName')}</label>
                <input
                  className="input"
                  value={envName}
                  onChange={(e) => setEnvName(e.target.value)}
                  placeholder="DEV / STG / PROD"
                  required
                />
              </div>
              <div className="field">
                <label>{t(language, 'dbType')}</label>
                <select
                  className="select"
                  value={dbKind}
                  onChange={(e) => handleDbKindChange(e.target.value as DbKind)}
                >
                  {DB_SPECS.map((s) => (
                    <option key={s.kind} value={s.kind}>
                      {s.label} [{s.driverBadge}]
                    </option>
                  ))}
                </select>
              </div>

              {spec.needsFile ? (
                <div className="field field-full">
                  <label>{t(language, 'sqliteFile')}</label>
                  <div style={{ display: 'flex', gap: 6 }}>
                    <input
                      className="input"
                      style={{ flex: 1 }}
                      value={filePath}
                      onChange={(e) => setFilePath(e.target.value)}
                      placeholder="C:\data\app.db (or :memory:)"
                    />
                    <button type="button" className="btn" onClick={handleBrowseSqlite}>
                      <FolderOpen size={14} /> {t(language, 'selectFile')}
                    </button>
                    {dbKind === 'sqlite' && (
                      <>
                        <button type="button" className="btn" onClick={handleCreateNewSqlite}>
                          <Plus size={14} /> {t(language, 'createNewDb')}
                        </button>
                        <button type="button" className="btn btn-success" onClick={handleCreateSampleSqlite}>
                          <Sparkles size={14} /> {t(language, 'createSampleDb')}
                        </button>
                      </>
                    )}
                  </div>
                </div>
              ) : (
                <>
                  <div className="field">
                    <label>{t(language, 'host')}</label>
                    <input className="input" value={host} onChange={(e) => setHost(e.target.value)} />
                  </div>
                  <div className="field">
                    <label>{t(language, 'port')}</label>
                    <input
                      className="input"
                      type="number"
                      value={port}
                      onChange={(e) => setPort(Number(e.target.value))}
                    />
                  </div>
                  <div className="field">
                    <label>{t(language, spec.schemaLabelKey)}</label>
                    <input className="input" value={schema} onChange={(e) => setSchema(e.target.value)} />
                  </div>
                  {(dbKind === 'postgresql' || dbKind === 'mssql') && (
                    <div className="field">
                      <label>{t(language, 'database')}</label>
                      <input
                        className="input"
                        value={extraDb}
                        onChange={(e) => setExtraDb(e.target.value)}
                        placeholder={dbKind === 'postgresql' ? 'postgres' : 'master'}
                      />
                    </div>
                  )}
                  <div className="field">
                    <label>{t(language, 'username')}</label>
                    <input className="input" value={username} onChange={(e) => setUsername(e.target.value)} />
                  </div>
                  <div className="field">
                    <label>{t(language, 'password')}</label>
                    <input
                      className="input"
                      type="password"
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                    />
                  </div>
                </>
              )}
            </div>
          ) : (
            <div className="form-grid">
              <div className="field field-full">
                <label>{t(language, 'loadConnectionFile')}</label>
                <input type="file" accept=".json,.csv" onChange={handleLocalFileChange} className="input" />
              </div>

              {allowUrlDownload && (
                <div className="field field-full">
                  <label>{t(language, 'connectionFileUrl')}</label>
                  <div style={{ display: 'flex', gap: 6 }}>
                    <input
                      className="input"
                      style={{ flex: 1 }}
                      placeholder="https://internal.example.com/dbtoolrw-connections.json"
                      value={fileUrl}
                      onChange={(e) => setFileUrl(e.target.value)}
                    />
                    <button type="button" className="btn" onClick={handleDownloadFromUrl} disabled={loading}>
                      <Download size={14} /> {t(language, 'downloadUrl')}
                    </button>
                  </div>
                </div>
              )}

              <div className="field field-full">
                <label>{t(language, 'selectEnvironment')}</label>
                <select
                  className="select"
                  value={selectedEnvIdx}
                  onChange={(e) => setSelectedEnvIdx(Number(e.target.value))}
                  disabled={fileEntries.length === 0}
                >
                  {fileEntries.map((entry, i) => (
                    <option key={i} value={i}>
                      [{entry.envName}] {entry.dbKind} — {entry.filePath || `${entry.host}:${entry.port}/${entry.schema}`}
                    </option>
                  ))}
                </select>
              </div>

              <div className="field">
                <label>{t(language, 'username')}</label>
                <input
                  className="input"
                  value={fileUsername}
                  onChange={(e) => setFileUsername(e.target.value)}
                />
              </div>
              <div className="field">
                <label>{t(language, 'password')}</label>
                <input
                  className="input"
                  type="password"
                  value={filePassword}
                  onChange={(e) => setFilePassword(e.target.value)}
                />
              </div>
            </div>
          )}

          {notice && (
            <div style={{ marginTop: 12, padding: '8px 10px', borderRadius: 6, background: 'rgba(34,197,94,0.12)', border: '1px solid rgba(34,197,94,0.35)', color: '#86efac', fontSize: 12 }}>
              {notice}
            </div>
          )}
          {error && (
            <div style={{ marginTop: 12, padding: '8px 10px', borderRadius: 6, background: 'var(--danger-soft)', border: '1px solid rgba(239,68,68,0.4)', color: '#fca5a5', fontSize: 12 }}>
              {error}
            </div>
          )}

          <div style={{ marginTop: 18, display: 'flex', justifyContent: 'flex-end' }}>
            <button type="submit" className="btn btn-primary" style={{ padding: '8px 22px' }} disabled={loading}>
              <Database size={14} /> {loading ? '...' : t(language, 'connect')}
            </button>
          </div>
        </form>
      </main>
    </div>
  );
};
