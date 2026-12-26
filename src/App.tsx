import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  AlertTriangle,
  Database,
  Download,
  FilePlus2,
  FileSpreadsheet,
  FolderUp,
  Globe,
  Layers,
  Lock,
  LogOut,
  Play,
  PlaySquare,
  RefreshCw,
  Save,
  Search,
  Settings,
  Shield,
  Table2,
  Upload,
  X,
} from 'lucide-react';
import {
  AppConfig,
  BatchExecutionResult,
  CellValue,
  ColumnMetaEntry,
  ConnectionFileEntry,
  ConnectionProfile,
  LanguageCode,
  RowChangeSet,
  SqlTab,
  TableAccessFlag,
  TableInfo,
  TableLayout,
  TableMetaEntry,
} from './types/db';
import { DB_SPEC_MAP } from './constants/databases';
import { LANGUAGE_OPTIONS, t } from './i18n';
import {
  ConnectResponse,
  applyRowChanges,
  commitTransaction,
  connectDb,
  disconnectDb,
  executeBatch,
  executeQuery,
  explainQuery,
  getTableLayout,
  listTables,
  loadAppConfig,
  loadStartupCsvConfigs,
  pickImportFolderFiles,
  rollbackTransaction,
  saveBinaryFile,
} from './services/api';
import {
  deleteSavedConnection,
  loadColumnMeta,
  loadSavedConnections,
  loadTableMeta,
  saveColumnMeta,
  saveTableMeta,
  upsertSavedConnection,
} from './utils/storage';
import {
  exportBatchWorkbook,
  exportTableData,
  parseColumnMetaCsv,
  parseConnectionFileText,
  parseCsvText,
  parseDataBuffer,
  parseTableMetaCsv,
} from './utils/dataIo';
import {
  appendWhereToSql,
  formatSqlQuery,
  isSingleTableQuery,
  splitSqlStatements,
  wildcardMatch,
} from './utils/sqlHelpers';
import { LoginScreen } from './components/LoginScreen';
import { SqlEditorPane } from './components/SqlEditorPane';
import { DataGrid } from './components/DataGrid';
import { AdminTab } from './components/AdminTab';
import {
  BatchResultDialog,
  NestedValueDialog,
  TableLayoutDialog,
} from './components/Dialogs';

function makeEmptyTab(idx: number, schema: string, sql = '', sourceTable?: string): SqlTab {
  return {
    id: `tab-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`,
    title: sourceTable ? sourceTable : `SQL ${idx}`,
    sql,
    schema,
    sourceTable,
    sourceSchema: sourceTable ? schema : undefined,
    result: null,
    isLoading: false,
    error: null,
    pendingTxId: null,
    pendingTxMessage: null,
    dirtyInserts: new Set(),
    dirtyUpdates: new Map(),
    dirtyDeletes: new Set(),
    originalRows: [],
    explainResult: null,
  };
}

function cellToJsonValue(v: CellValue): unknown {
  if (v === null || v === undefined) return null;
  if (typeof v === 'object') {
    if (v.__type === 'nested') return v.json;
    if (v.__type === 'binary') return null;
  }
  return v;
}

export default function App() {
  const [config, setConfig] = useState<AppConfig>({
    defaultLanguage: 'ja',
    appTitle: 'DBToolRW',
    defaultRowLimit: 100,
    maxDisplayRows: 1000,
    allowConnectionFileDownload: true,
    theme: 'dark',
  });
  const [language, setLanguage] = useState<LanguageCode>('ja');
  const [savedConnections, setSavedConnections] = useState<ConnectionProfile[]>(() =>
    loadSavedConnections()
  );
  const [startupConnections, setStartupConnections] = useState<ConnectionFileEntry[]>([]);
  const [tableMeta, setTableMeta] = useState<TableMetaEntry[]>(() => loadTableMeta());
  const [columnMeta, setColumnMeta] = useState<ColumnMetaEntry[]>(() => loadColumnMeta());

  // Active DB session
  const [session, setSession] = useState<ConnectResponse | null>(null);
  const [activeSchema, setActiveSchema] = useState('');
  const [tables, setTables] = useState<TableInfo[]>([]);
  const [tableSearch, setTableSearch] = useState('');
  const [topTab, setTopTab] = useState<'sql' | 'admin'>('sql');

  // SQL Tabs
  const [tabs, setTabs] = useState<SqlTab[]>([]);
  const [activeTabId, setActiveTabId] = useState<string>('');
  const tabCounter = useRef(1);

  // Modals / Status
  const [layoutDialog, setLayoutDialog] = useState<TableLayout | null>(null);
  const [batchDialog, setBatchDialog] = useState<BatchExecutionResult | null>(null);
  const [optionsOpen, setOptionsOpen] = useState(false);
  const [exportDialogMode, setExportDialogMode] = useState<'single' | 'batch' | null>(null);
  const [nestedDialog, setNestedDialog] = useState<{
    rowIdx: number;
    colIdx: number;
    colName: string;
    json: unknown;
  } | null>(null);
  const [toast, setToast] = useState<string | null>(null);
  const singleImportInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    loadAppConfig().then((cfg) => {
      setConfig(cfg);
      setLanguage(cfg.defaultLanguage);
    });
    loadStartupCsvConfigs()
      .then((csvs) => {
        if (csvs.errors && csvs.errors.length > 0) {
          console.warn('Startup CSV sync warnings:', csvs.errors);
        }
        if (csvs.connectionsCsv) {
          try {
            const parsed = parseConnectionFileText(csvs.connectionsCsv);
            if (parsed.length > 0) {
              setStartupConnections(parsed);
            }
          } catch (e) {
            console.warn('Failed to parse connections.csv:', e);
          }
        }
        if (csvs.tableMetaFiles && csvs.tableMetaFiles.length > 0) {
          const loadedTableMeta: TableMetaEntry[] = [];
          let hasValidTableFile = false;
          for (const f of csvs.tableMetaFiles) {
            try {
              const { headers } = parseCsvText(f.content);
              const hasTableName = headers.some((h) => h.trim().toLowerCase() === 'tablename');
              if (hasTableName) {
                hasValidTableFile = true;
                loadedTableMeta.push(...parseTableMetaCsv(f.content, f.envName));
              }
            } catch (e) {
              console.warn(`Failed to parse ${f.fileName}:`, e);
            }
          }
          if (hasValidTableFile) {
            setTableMeta(loadedTableMeta);
          }
        }
        if (csvs.columnMetaFiles && csvs.columnMetaFiles.length > 0) {
          const loadedColumnMeta: ColumnMetaEntry[] = [];
          let hasValidColumnFile = false;
          for (const f of csvs.columnMetaFiles) {
            try {
              const { headers } = parseCsvText(f.content);
              const hasTableName = headers.some((h) => h.trim().toLowerCase() === 'tablename');
              const hasColumnName = headers.some((h) => h.trim().toLowerCase() === 'columnname');
              if (hasTableName && hasColumnName) {
                hasValidColumnFile = true;
                loadedColumnMeta.push(...parseColumnMetaCsv(f.content, f.envName));
              }
            } catch (e) {
              console.warn(`Failed to parse ${f.fileName}:`, e);
            }
          }
          if (hasValidColumnFile) {
            setColumnMeta(loadedColumnMeta);
          }
        }
      })
      .catch((e) => {
        console.warn('Failed to load startup CSV configs:', e);
      });
  }, []);

  const showToast = (msg: string) => {
    setToast(msg);
    setTimeout(() => setToast((prev) => (prev === msg ? null : prev)), 4000);
  };

  const activeTab = useMemo(
    () => tabs.find((x) => x.id === activeTabId) ?? tabs[0] ?? null,
    [tabs, activeTabId]
  );

  const updateTab = (tabId: string, updater: (prev: SqlTab) => SqlTab) => {
    setTabs((prev) => prev.map((x) => (x.id === tabId ? updater(x) : x)));
  };

  const getTableFlags = (tableName: string, schema: string): Set<TableAccessFlag> => {
    const flags = new Set<TableAccessFlag>();
    if (!session) return flags;
    for (const m of tableMeta) {
      const envMatch =
        m.envName.toUpperCase() === 'ALL' ||
        m.envName.toUpperCase() === session.envName.toUpperCase();
      const schemaMatch = !m.schema || m.schema === schema;
      if (envMatch && schemaMatch && m.tableName === tableName) {
        flags.add(m.flag);
      }
    }
    return flags;
  };

  const activeTableFlags = useMemo(() => {
    if (!activeTab) return new Set<TableAccessFlag>();
    const tbl = activeTab.result?.sourceTable || activeTab.sourceTable;
    const sch = activeTab.result?.sourceSchema || activeTab.sourceSchema || activeSchema;
    return tbl ? getTableFlags(tbl, sch) : new Set<TableAccessFlag>();
  }, [activeTab, activeSchema, tableMeta, session]);

  const isActiveGridReadonly = activeTableFlags.has('readonly');

  const handleConnect = async (profile: ConnectionProfile) => {
    const resp = await connectDb(profile);
    const updatedList = upsertSavedConnection(profile);
    setSavedConnections(updatedList);
    setSession(resp);
    setActiveSchema(resp.currentSchema);
    setTopTab('sql');
    const tbls = await listTables(resp.sessionId, resp.currentSchema);
    setTables(tbls);
    tabCounter.current = 1;
    const spec = DB_SPEC_MAP[resp.dbKind];
    const first = makeEmptyTab(tabCounter.current++, resp.currentSchema, spec.queryPlaceholder);
    setTabs([first]);
    setActiveTabId(first.id);
  };

  const handleDisconnect = async () => {
    if (session) {
      await disconnectDb(session.sessionId);
    }
    setSession(null);
    setTables([]);
    setTabs([]);
    setActiveTabId('');
  };

  const handleSchemaChange = async (newSchema: string) => {
    setActiveSchema(newSchema);
    if (!session) return;
    try {
      const tbls = await listTables(session.sessionId, newSchema);
      setTables(tbls);
    } catch (e) {
      showToast(String(e));
    }
  };

  const filteredTables = useMemo(
    () => tables.filter((tbl) => wildcardMatch(tbl.name, tableSearch)),
    [tables, tableSearch]
  );

  const handleClickTable = async (tbl: TableInfo) => {
    if (!session) return;
    const spec = DB_SPEC_MAP[session.dbKind];
    const sql = spec.sampleSelect(tbl.name, spec.needsSchema ? tbl.schema : undefined);
    const newTab = makeEmptyTab(tabCounter.current++, tbl.schema || activeSchema, sql, tbl.name);
    setTabs((prev) => [...prev, newTab]);
    setActiveTabId(newTab.id);

    const flags = getTableFlags(tbl.name, tbl.schema);
    if (flags.has('high_load')) {
      showToast(`${t(language, 'statusHighLoad')}: ${tbl.name}`);
    }
    try {
      const layout = await getTableLayout(session.sessionId, tbl.schema || activeSchema, tbl.name);
      updateTab(newTab.id, (prev) => ({ ...prev, tableColumns: layout.columns }));
    } catch {
      // ignore if layout unavailable
    }
  };

  const handleNewSqlTab = () => {
    const tnew = makeEmptyTab(tabCounter.current++, activeSchema, '');
    setTabs((prev) => [...prev, tnew]);
    setActiveTabId(tnew.id);
  };

  const handleCloseTab = (id: string, e: React.MouseEvent) => {
    e.stopPropagation();
    setTabs((prev) => {
      const next = prev.filter((x) => x.id !== id);
      if (activeTabId === id) setActiveTabId(next[0]?.id ?? '');
      return next;
    });
  };

  const handleRunSql = async () => {
    if (!session || !activeTab || !activeTab.sql.trim()) return;
    const tabId = activeTab.id;
    updateTab(tabId, (p) => ({ ...p, isLoading: true, error: null, explainResult: null }));
    try {
      const res = await executeQuery(
        session.sessionId,
        activeTab.sql,
        activeTab.schema || activeSchema,
        config.defaultRowLimit,
        false
      );
      if (res.transactionId) {
        updateTab(tabId, (p) => ({
          ...p,
          isLoading: false,
          result: res,
          pendingTxId: res.transactionId ?? null,
          pendingTxMessage: t(language, 'confirmTxMessage', { count: res.affectedRows }),
        }));
      } else {
        updateTab(tabId, (p) => ({
          ...p,
          isLoading: false,
          result: res,
          originalRows: res.rows.map((r) => [...r]),
          dirtyInserts: new Set(),
          dirtyUpdates: new Map(),
          dirtyDeletes: new Set(),
        }));
      }
    } catch (e) {
      updateTab(tabId, (p) => ({ ...p, isLoading: false, error: String(e) }));
    }
  };

  const handleRunBatch = async () => {
    if (!session || !activeTab || !activeTab.sql.trim()) return;
    try {
      const res = await executeBatch(
        session.sessionId,
        activeTab.sql,
        activeTab.schema || activeSchema
      );
      setBatchDialog(res);
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleCommitSingleTx = async () => {
    if (!session || !activeTab?.pendingTxId) return;
    try {
      await commitTransaction(session.sessionId, activeTab.pendingTxId);
      updateTab(activeTab.id, (p) => ({ ...p, pendingTxId: null, pendingTxMessage: null }));
      showToast(t(language, 'dirtyChangesCommitted'));
      const tbls = await listTables(session.sessionId, activeSchema);
      setTables(tbls);
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleRollbackSingleTx = async () => {
    if (!session || !activeTab?.pendingTxId) return;
    try {
      await rollbackTransaction(session.sessionId, activeTab.pendingTxId);
      updateTab(activeTab.id, (p) => ({ ...p, pendingTxId: null, pendingTxMessage: null }));
      showToast(t(language, 'commitRolledBack'));
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleCommitBatchTx = async () => {
    if (!session || !batchDialog?.transactionId) {
      setBatchDialog(null);
      return;
    }
    try {
      await commitTransaction(session.sessionId, batchDialog.transactionId);
      setBatchDialog(null);
      showToast(t(language, 'dirtyChangesCommitted'));
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleRollbackBatchTx = async () => {
    if (!session || !batchDialog?.transactionId) {
      setBatchDialog(null);
      return;
    }
    try {
      await rollbackTransaction(session.sessionId, batchDialog.transactionId);
      setBatchDialog(null);
      showToast(t(language, 'commitRolledBack'));
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleExplain = async () => {
    if (!session || !activeTab || !activeTab.sql.trim()) return;
    try {
      const plan = await explainQuery(
        session.sessionId,
        activeTab.sql,
        activeTab.schema || activeSchema
      );
      updateTab(activeTab.id, (p) => ({ ...p, explainResult: plan }));
    } catch (e) {
      showToast(String(e));
    }
  };

  const handleOpenTableLayout = async () => {
    if (!session || !activeTab) return;
    const tbl = activeTab.result?.sourceTable || activeTab.sourceTable;
    const sch = activeTab.result?.sourceSchema || activeTab.sourceSchema || activeSchema;
    if (!tbl) {
      showToast('Select a table first to view layout.');
      return;
    }
    try {
      const layout = await getTableLayout(session.sessionId, sch, tbl);
      setLayoutDialog(layout);
    } catch (e) {
      showToast(String(e));
    }
  };

  // Grid edit handlers
  const handleCellEdit = (rowIdx: number, colIdx: number, value: CellValue) => {
    if (!activeTab?.result || isActiveGridReadonly) return;
    updateTab(activeTab.id, (p) => {
      if (!p.result) return p;
      const newRows = p.result.rows.map((r, i) =>
        i === rowIdx ? r.map((c, j) => (j === colIdx ? value : c)) : r
      );
      const nextUpdates = new Map(p.dirtyUpdates);
      if (!p.dirtyInserts.has(rowIdx)) {
        const set = new Set(nextUpdates.get(rowIdx) ?? []);
        set.add(colIdx);
        nextUpdates.set(rowIdx, set);
      }
      return {
        ...p,
        result: { ...p.result, rows: newRows },
        dirtyUpdates: nextUpdates,
      };
    });
  };

  const handleAddRows = (insertAt: number, count: number) => {
    if (!activeTab?.result || isActiveGridReadonly) return;
    updateTab(activeTab.id, (p) => {
      if (!p.result) return p;
      const colLen = p.result.columns.length;
      const blanks: CellValue[][] = Array.from({ length: count }, () =>
        Array.from({ length: colLen }, () => null)
      );
      const nextRows = [
        ...p.result.rows.slice(0, insertAt),
        ...blanks,
        ...p.result.rows.slice(insertAt),
      ];
      const nextInserts = new Set<number>();
      for (const idx of p.dirtyInserts) nextInserts.add(idx >= insertAt ? idx + count : idx);
      for (let i = 0; i < count; i++) nextInserts.add(insertAt + i);
      return {
        ...p,
        result: { ...p.result, rows: nextRows },
        dirtyInserts: nextInserts,
      };
    });
  };

  const handlePasteRows = (insertAt: number, parsedRows: string[][]) => {
    if (!activeTab?.result || isActiveGridReadonly) return;
    updateTab(activeTab.id, (p) => {
      if (!p.result) return p;
      const colLen = p.result.columns.length;
      const newRowsData: CellValue[][] = parsedRows.map((arr) =>
        Array.from({ length: colLen }, (_, ci) => {
          const v = arr[ci];
          return v === undefined || v === 'NULL' ? null : v;
        })
      );
      const nextRows = [
        ...p.result.rows.slice(0, insertAt),
        ...newRowsData,
        ...p.result.rows.slice(insertAt),
      ];
      const nextInserts = new Set<number>();
      for (const idx of p.dirtyInserts) {
        nextInserts.add(idx >= insertAt ? idx + newRowsData.length : idx);
      }
      for (let i = 0; i < newRowsData.length; i++) nextInserts.add(insertAt + i);
      return {
        ...p,
        result: { ...p.result, rows: nextRows },
        dirtyInserts: nextInserts,
      };
    });
  };

  const handleDeleteRows = (rowIndices: number[]) => {
    if (!activeTab?.result || isActiveGridReadonly) return;
    updateTab(activeTab.id, (p) => {
      if (!p.result) return p;
      const nextDeletes = new Set(p.dirtyDeletes);
      for (const ri of rowIndices) {
        if (nextDeletes.has(ri)) nextDeletes.delete(ri);
        else nextDeletes.add(ri);
      }
      return { ...p, dirtyDeletes: nextDeletes };
    });
  };

  const dirtyCount = activeTab
    ? activeTab.dirtyInserts.size + activeTab.dirtyUpdates.size + activeTab.dirtyDeletes.size
    : 0;

  const handleCommitGridChanges = async () => {
    if (!session || !activeTab?.result || dirtyCount === 0) return;
    const tbl = activeTab.result.sourceTable || activeTab.sourceTable;
    const sch = activeTab.result.sourceSchema || activeTab.sourceSchema || activeSchema;
    if (!tbl) {
      showToast('Target table unknown.');
      return;
    }
    const cols = activeTab.result.columns;
    const pks = cols.filter((c) => c.isPrimaryKey).map((c) => c.name);
    if (pks.length === 0 && (activeTab.dirtyUpdates.size > 0 || activeTab.dirtyDeletes.size > 0)) {
      showToast(t(language, 'noPrimaryKeyWarning'));
      return;
    }

    const changeSet: RowChangeSet = {
      schema: sch,
      tableName: tbl,
      primaryKeys: pks,
      columns: cols.map((c) => c.name),
      inserts: [],
      updates: [],
      deletes: [],
    };

    for (const ri of activeTab.dirtyInserts) {
      if (activeTab.dirtyDeletes.has(ri)) continue;
      const obj: Record<string, unknown> = {};
      cols.forEach((c, ci) => {
        const val = activeTab.result!.rows[ri]?.[ci];
        if (val !== null && val !== undefined && !(typeof val === 'object' && val.__type === 'binary')) {
          obj[c.name] = cellToJsonValue(val);
        }
      });
      changeSet.inserts.push(obj);
    }

    for (const [ri, colSet] of activeTab.dirtyUpdates.entries()) {
      if (activeTab.dirtyInserts.has(ri) || activeTab.dirtyDeletes.has(ri)) continue;
      const pkMap: Record<string, unknown> = {};
      pks.forEach((pk) => {
        const ci = cols.findIndex((c) => c.name === pk);
        pkMap[pk] = cellToJsonValue(activeTab.originalRows[ri]?.[ci] ?? null);
      });
      const ch: Record<string, unknown> = {};
      for (const ci of colSet) {
        ch[cols[ci].name] = cellToJsonValue(activeTab.result.rows[ri]?.[ci] ?? null);
      }
      changeSet.updates.push({ pk: pkMap, changes: ch });
    }

    for (const ri of activeTab.dirtyDeletes) {
      if (activeTab.dirtyInserts.has(ri)) continue;
      const pkMap: Record<string, unknown> = {};
      pks.forEach((pk) => {
        const ci = cols.findIndex((c) => c.name === pk);
        pkMap[pk] = cellToJsonValue(activeTab.originalRows[ri]?.[ci] ?? null);
      });
      changeSet.deletes.push({ pk: pkMap });
    }

    try {
      const affected = await applyRowChanges(session.sessionId, changeSet);
      showToast(`${t(language, 'dirtyChangesCommitted')} (${affected})`);
      await handleRunSql();
    } catch (e) {
      showToast(String(e));
    }
  };

  // Export CSV / Excel (fetches ALL rows, bypassing 1000 row UI display cap!)
  const handleExportConfirm = async (format: 'csv' | 'xlsx') => {
    setExportDialogMode(null);
    if (!session || !activeTab?.sql.trim()) return;
    try {
      if (exportDialogMode === 'single') {
        const full = await executeQuery(
          session.sessionId,
          activeTab.sql,
          activeTab.schema || activeSchema,
          null,
          true
        );
        const name = activeTab.result?.sourceTable || activeTab.sourceTable || 'export';
        await exportTableData(name, full.columns.map((c) => c.name), full.rows, format);
        showToast(`Exported ${full.rows.length} rows (${format.toUpperCase()})`);
      } else {
        const stmts = splitSqlStatements(activeTab.sql);
        const sheets: Array<{ name: string; headers: string[]; rows: CellValue[][] }> = [];
        for (let i = 0; i < stmts.length; i++) {
          const full = await executeQuery(
            session.sessionId,
            stmts[i],
            activeTab.schema || activeSchema,
            null,
            true
          );
          if (format === 'csv') {
            await exportTableData(
              full.sourceTable || `query_${i + 1}`,
              full.columns.map((c) => c.name),
              full.rows,
              'csv'
            );
          } else {
            sheets.push({
              name: full.sourceTable || `Query_${i + 1}`,
              headers: full.columns.map((c) => c.name),
              rows: full.rows,
            });
          }
        }
        if (format === 'xlsx' && sheets.length > 0) {
          await exportBatchWorkbook('batch_export', sheets);
        }
        showToast(`Batch exported ${stmts.length} query(ies)`);
      }
    } catch (e) {
      showToast(String(e));
    }
  };

  const canSingleImport = useMemo(() => {
    if (!activeTab) return false;
    return isSingleTableQuery(activeTab.sql, activeTab.sourceTable);
  }, [activeTab]);

  const handleSingleImportFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file || !session || !activeTab?.sourceTable) return;
    try {
      const buf = await file.arrayBuffer();
      const { headers, rows } = parseDataBuffer(file.name, buf);
      const inserts = rows
        .filter((r) => r.some((v) => v !== null && v !== ''))
        .map((r) => {
          const obj: Record<string, unknown> = {};
          headers.forEach((h, i) => {
            if (h) obj[h] = r[i] ?? null;
          });
          return obj;
        });
      const affected = await applyRowChanges(session.sessionId, {
        schema: activeTab.sourceSchema || activeSchema,
        tableName: activeTab.sourceTable,
        primaryKeys: [],
        columns: headers,
        inserts,
        updates: [],
        deletes: [],
      });
      showToast(`Imported ${affected} row(s) into ${activeTab.sourceTable}`);
      await handleRunSql();
    } catch (err) {
      showToast(String(err));
    }
  };

  const handleBatchImportFolder = async () => {
    if (!session) return;
    try {
      const files = await pickImportFolderFiles();
      if (files.length === 0) {
        showToast('No .csv or .xlsx files selected.');
        return;
      }
      let total = 0;
      for (const f of files) {
        const { headers, rows } = parseDataBuffer(f.name, f.buffer);
        const inserts = rows
          .filter((r) => r.some((v) => v !== null && v !== ''))
          .map((r) => {
            const obj: Record<string, unknown> = {};
            headers.forEach((h, i) => {
              if (h) obj[h] = r[i] ?? null;
            });
            return obj;
          });
        total += await applyRowChanges(session.sessionId, {
          schema: activeSchema,
          tableName: f.tableName,
          primaryKeys: [],
          columns: headers,
          inserts,
          updates: [],
          deletes: [],
        });
      }
      showToast(`Batch imported ${total} row(s) across ${files.length} file(s).`);
    } catch (e) {
      showToast(String(e));
    }
  };

  if (!session) {
    return (
      <LoginScreen
        language={language}
        onChangeLanguage={setLanguage}
        savedConnections={savedConnections}
        initialConnectionEntries={startupConnections}
        onDeleteSaved={(id) => setSavedConnections(deleteSavedConnection(id))}
        onConnect={handleConnect}
        allowUrlDownload={config.allowConnectionFileDownload}
      />
    );
  }

  return (
    <div className="workspace-shell">
      {/* Top Bar with Tab 1 (SQL Execution) / Tab 2 (Admin) */}
      <header className="topbar">
        <div style={{ display: 'flex', alignItems: 'center', gap: 7, fontWeight: 700, marginRight: 10 }}>
          <Database size={16} color="#3b82f6" />
          <span>{config.appTitle}</span>
        </div>

        <button
          className={`top-tab ${topTab === 'sql' ? 'active' : ''}`}
          onClick={() => setTopTab('sql')}
        >
          <Table2 size={14} /> {t(language, 'tabSql')}
        </button>
        <button
          className={`top-tab ${topTab === 'admin' ? 'active' : ''}`}
          onClick={() => setTopTab('admin')}
        >
          <Shield size={14} /> {t(language, 'tabAdmin')}
        </button>

        <div style={{ marginLeft: 'auto', display: 'flex', alignItems: 'center', gap: 8 }}>
          <span className="badge badge-blue">{session.envName}</span>
          <span className="badge badge-gray">{DB_SPEC_MAP[session.dbKind].label}</span>
          <div style={{ display: 'flex', alignItems: 'center', gap: 4 }}>
            <Globe size={13} color="var(--text-secondary)" />
            <select
              className="select"
              style={{ padding: '2px 6px', fontSize: 11 }}
              value={language}
              onChange={(e) => setLanguage(e.target.value as LanguageCode)}
            >
              {LANGUAGE_OPTIONS.map((l) => (
                <option key={l.code} value={l.code}>
                  {l.label} — {l.nativeName}
                </option>
              ))}
            </select>
          </div>
          <button className="btn btn-sm btn-danger" onClick={handleDisconnect}>
            <LogOut size={12} /> {t(language, 'disconnect')}
          </button>
        </div>
      </header>

      {topTab === 'sql' ? (
        <>
          {/* Menu Bar */}
          <nav className="menubar">
            <button className="btn btn-sm" onClick={handleNewSqlTab}>
              <FilePlus2 size={13} /> {t(language, 'newSqlTab')}
            </button>
            <button className="btn btn-sm btn-primary" onClick={handleRunSql} disabled={!activeTab}>
              <Play size={13} /> {t(language, 'runSql')}
            </button>
            <button className="btn btn-sm" onClick={handleRunBatch} disabled={!activeTab}>
              <PlaySquare size={13} /> {t(language, 'runBatchSql')}
            </button>
            <button
              className={`btn btn-sm ${dirtyCount > 0 ? 'btn-success' : ''}`}
              onClick={handleCommitGridChanges}
              disabled={dirtyCount === 0 || isActiveGridReadonly}
            >
              <Save size={13} /> {t(language, 'commitChanges')} {dirtyCount > 0 ? `(${dirtyCount})` : ''}
            </button>
            <div className="menubar-sep" />
            <button
              className="btn btn-sm"
              onClick={() => setExportDialogMode('single')}
              disabled={!activeTab?.sql.trim()}
            >
              <Download size={13} /> {t(language, 'exportCsvExcel')}
            </button>
            <button
              className="btn btn-sm"
              onClick={() => setExportDialogMode('batch')}
              disabled={!activeTab?.sql.trim()}
            >
              <FileSpreadsheet size={13} /> {t(language, 'batchExportCsvExcel')}
            </button>
            <button
              className="btn btn-sm"
              onClick={() => {
                if (!canSingleImport) {
                  showToast(t(language, 'importRequireSingleTable'));
                  return;
                }
                singleImportInputRef.current?.click();
              }}
              disabled={isActiveGridReadonly}
              title={t(language, 'importRequireSingleTable')}
            >
              <Upload size={13} /> {t(language, 'importCsvExcel')}
            </button>
            <input
              ref={singleImportInputRef}
              type="file"
              accept=".csv,.xlsx"
              hidden
              onChange={handleSingleImportFile}
            />
            <button className="btn btn-sm" onClick={handleBatchImportFolder}>
              <FolderUp size={13} /> {t(language, 'batchImportCsvExcel')}
            </button>
            <div className="menubar-sep" />
            <button className="btn btn-sm" onClick={handleOpenTableLayout} disabled={!activeTab}>
              <Layers size={13} /> {t(language, 'tableLayout')}
            </button>
            <button className="btn btn-sm" onClick={() => setOptionsOpen(true)}>
              <Settings size={13} /> {t(language, 'options')}
            </button>
          </nav>

          {/* Main Body: Left Panel + Main SQL Panel */}
          <div className="workspace-body">
            {/* Left Panel: Schema & Table Search */}
            <aside className="left-panel">
              <div style={{ padding: 8, borderBottom: '1px solid var(--border)', display: 'flex', flexDirection: 'column', gap: 6 }}>
                <div style={{ display: 'flex', gap: 6 }}>
                  <select
                    className="select"
                    style={{ flex: 1, padding: '4px 6px' }}
                    value={activeSchema}
                    onChange={(e) => handleSchemaChange(e.target.value)}
                  >
                    {session.schemas.map((s) => (
                      <option key={s} value={s}>
                        {s}
                      </option>
                    ))}
                  </select>
                  <button className="btn btn-sm" onClick={() => handleSchemaChange(activeSchema)}>
                    <RefreshCw size={12} />
                  </button>
                </div>
                <div style={{ position: 'relative', display: 'flex', alignItems: 'center' }}>
                  <Search size={13} style={{ position: 'absolute', left: 8, color: 'var(--text-muted)' }} />
                  <input
                    className="input"
                    style={{ width: '100%', paddingLeft: 26, paddingTop: 4, paddingBottom: 4 }}
                    placeholder={t(language, 'searchPlaceholder')}
                    value={tableSearch}
                    onChange={(e) => setTableSearch(e.target.value)}
                  />
                </div>
              </div>

              <div className="table-list">
                {filteredTables.length === 0 ? (
                  <div style={{ padding: 12, color: 'var(--text-muted)', fontSize: 12 }}>
                    {t(language, 'noTables')}
                  </div>
                ) : (
                  filteredTables.map((tbl) => {
                    const flags = getTableFlags(tbl.name, tbl.schema);
                    const isDeprecated = flags.has('deprecated');
                    const isRo = flags.has('readonly');
                    const isHigh = flags.has('high_load');
                    return (
                      <div
                        key={`${tbl.schema}.${tbl.name}`}
                        className={`table-item ${isDeprecated ? 'deprecated' : ''} ${
                          activeTab?.sourceTable === tbl.name ? 'active' : ''
                        }`}
                        onClick={() => handleClickTable(tbl)}
                        title={tbl.comment || tbl.name}
                      >
                        <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
                          <Table2 size={13} color={isDeprecated ? '#64748b' : '#60a5fa'} />
                          <span
                            className="table-name"
                            style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}
                          >
                            {isDeprecated ? <s>{tbl.name}</s> : tbl.name}
                          </span>
                        </div>
                        <div style={{ display: 'flex', alignItems: 'center', gap: 3 }}>
                          {isRo && <Lock size={11} color="#fcd34d" />}
                          {isHigh && <AlertTriangle size={11} color="#f87171" />}
                        </div>
                      </div>
                    );
                  })
                )}
              </div>
            </aside>

            {/* Main Panel */}
            <main className="main-panel">
              {/* SQL Tabs */}
              <div className="sql-tabs-bar">
                {tabs.map((tab) => (
                  <div
                    key={tab.id}
                    className={`sql-tab ${tab.id === activeTab?.id ? 'active' : ''}`}
                    onClick={() => setActiveTabId(tab.id)}
                  >
                    <span>{tab.title}</span>
                    {tabs.length > 1 && (
                      <X
                        size={12}
                        style={{ opacity: 0.7 }}
                        onClick={(e) => handleCloseTab(tab.id, e)}
                      />
                    )}
                  </div>
                ))}
              </div>

              {activeTab && (
                <>
                  <SqlEditorPane
                    language={language}
                    dbKind={session.dbKind}
                    value={activeTab.sql}
                    onChange={(v) => updateTab(activeTab.id, (p) => ({ ...p, sql: v }))}
                    onFormat={() =>
                      updateTab(activeTab.id, (p) => ({
                        ...p,
                        sql: formatSqlQuery(p.sql, session.dbKind),
                      }))
                    }
                    onExplain={handleExplain}
                    onRunShortcut={handleRunSql}
                    tables={tables}
                    activeTable={activeTab.sourceTable}
                    activeTableColumns={activeTab.tableColumns}
                  />

                  {activeTab.explainResult && (
                    <div
                      style={{
                        background: 'var(--bg-surface)',
                        borderBottom: '1px solid var(--border)',
                        padding: '8px 12px',
                        fontFamily: 'var(--font-mono)',
                        fontSize: 12,
                        whiteSpace: 'pre-wrap',
                        color: '#93c5fd',
                        maxHeight: 140,
                        overflow: 'auto',
                      }}
                    >
                      {activeTab.explainResult}
                    </div>
                  )}

                  {activeTab.error && (
                    <div
                      style={{
                        background: 'var(--danger-soft)',
                        borderBottom: '1px solid rgba(239,68,68,0.4)',
                        color: '#fca5a5',
                        padding: '8px 12px',
                        fontSize: 12,
                      }}
                    >
                      {activeTab.error}
                    </div>
                  )}

                  {activeTab.pendingTxId && (
                    <div
                      style={{
                        background: 'rgba(245, 158, 11, 0.14)',
                        borderBottom: '1px solid rgba(245, 158, 11, 0.45)',
                        padding: '8px 12px',
                        display: 'flex',
                        alignItems: 'center',
                        justifyContent: 'space-between',
                        gap: 12,
                      }}
                    >
                      <span style={{ color: '#fcd34d' }}>{activeTab.pendingTxMessage}</span>
                      <div style={{ display: 'flex', gap: 8 }}>
                        <button className="btn btn-sm btn-danger" onClick={handleRollbackSingleTx}>
                          {t(language, 'rollback')}
                        </button>
                        <button className="btn btn-sm btn-success" onClick={handleCommitSingleTx}>
                          {t(language, 'commit')}
                        </button>
                      </div>
                    </div>
                  )}

                  <div className="grid-pane">
                    {activeTab.isLoading ? (
                      <div style={{ padding: 24, color: 'var(--text-secondary)' }}>Loading...</div>
                    ) : activeTab.result && activeTab.result.columns.length > 0 ? (
                      <DataGrid
                        language={language}
                        columns={activeTab.result.columns}
                        rows={activeTab.result.rows}
                        isReadonly={isActiveGridReadonly}
                        dirtyInserts={activeTab.dirtyInserts}
                        dirtyUpdates={activeTab.dirtyUpdates}
                        dirtyDeletes={activeTab.dirtyDeletes}
                        onCellEdit={handleCellEdit}
                        onAddRows={handleAddRows}
                        onDeleteRows={handleDeleteRows}
                        onPasteRows={handlePasteRows}
                        onAppendWhere={(whereClause) =>
                          updateTab(activeTab.id, (p) => ({
                            ...p,
                            sql: appendWhereToSql(p.sql, whereClause),
                          }))
                        }
                        onOpenNested={(rowIdx, colIdx, colName, json) =>
                          setNestedDialog({ rowIdx, colIdx, colName, json })
                        }
                        onDownloadBinary={async (colName, base64) => {
                          const saved = await saveBinaryFile(`${colName}.bin`, base64);
                          if (saved) showToast(`Saved binary: ${saved}`);
                        }}
                      />
                    ) : (
                      <div style={{ padding: 24, color: 'var(--text-muted)' }}>
                        {activeTab.result?.message || t(language, 'statusReady')}
                      </div>
                    )}
                  </div>
                </>
              )}
            </main>
          </div>

          {/* Status Bar */}
          <footer className="statusbar">
            <div style={{ display: 'flex', alignItems: 'center', gap: 12 }}>
              {activeTab?.result?.truncatedAt1000 ? (
                <span style={{ color: '#fcd34d', fontWeight: 600 }}>
                  ⚠ {t(language, 'statusLimitExceeded')}
                </span>
              ) : (
                <span>
                  {activeTab?.result
                    ? activeTab.result.queryType === 'select'
                      ? t(language, 'statusRows', { count: activeTab.result.rows.length })
                      : t(language, 'statusAffected', { count: activeTab.result.affectedRows })
                    : t(language, 'statusReady')}
                </span>
              )}
              {activeTab?.result && (
                <span>{t(language, 'statusExecTime', { ms: activeTab.result.executionMs })}</span>
              )}
              {dirtyCount > 0 && (
                <span style={{ color: '#fcd34d' }}>
                  {t(language, 'statusDirty', { count: dirtyCount })}
                </span>
              )}
              {isActiveGridReadonly && (
                <span className="badge badge-amber">{t(language, 'statusReadonly')}</span>
              )}
              {activeTableFlags.has('high_load') && (
                <span className="badge badge-red">{t(language, 'statusHighLoad')}</span>
              )}
            </div>
            <div style={{ color: 'var(--text-muted)' }}>{t(language, 'shiftArrowHint')}</div>
          </footer>
        </>
      ) : (
        <AdminTab
          language={language}
          savedConnections={savedConnections}
          tableMeta={tableMeta}
          columnMeta={columnMeta}
          onUpdateTableMeta={(entries) => {
            setTableMeta(entries);
            saveTableMeta(entries);
          }}
          onUpdateColumnMeta={(entries) => {
            setColumnMeta(entries);
            saveColumnMeta(entries);
          }}
        />
      )}

      {/* Dialogs */}
      {layoutDialog && (
        <TableLayoutDialog
          language={language}
          layout={layoutDialog}
          envName={session.envName}
          columnMeta={columnMeta}
          onClose={() => setLayoutDialog(null)}
        />
      )}

      {batchDialog && (
        <BatchResultDialog
          language={language}
          batch={batchDialog}
          onCommit={handleCommitBatchTx}
          onRollback={handleRollbackBatchTx}
        />
      )}

      {nestedDialog && (
        <NestedValueDialog
          language={language}
          colName={nestedDialog.colName}
          initialJson={nestedDialog.json}
          isReadonly={isActiveGridReadonly}
          onSave={(parsed) => {
            handleCellEdit(nestedDialog.rowIdx, nestedDialog.colIdx, {
              __type: 'nested',
              json: parsed,
            });
            setNestedDialog(null);
          }}
          onClose={() => setNestedDialog(null)}
        />
      )}

      {optionsOpen && (
        <div className="modal-backdrop" onClick={() => setOptionsOpen(false)}>
          <div className="modal-box" style={{ maxWidth: 440 }} onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <span>{t(language, 'options')}</span>
              <button className="btn btn-sm" onClick={() => setOptionsOpen(false)}>
                <X size={14} />
              </button>
            </div>
            <div className="modal-body" style={{ color: 'var(--text-secondary)' }}>
              {t(language, 'optionsPending')}
            </div>
            <div className="modal-footer">
              <button className="btn" onClick={() => setOptionsOpen(false)}>
                {t(language, 'close')}
              </button>
            </div>
          </div>
        </div>
      )}

      {exportDialogMode && (
        <div className="modal-backdrop" onClick={() => setExportDialogMode(null)}>
          <div className="modal-box" style={{ maxWidth: 380 }} onClick={(e) => e.stopPropagation()}>
            <div className="modal-header">
              <span>{t(language, 'exportFormatTitle')}</span>
              <button className="btn btn-sm" onClick={() => setExportDialogMode(null)}>
                <X size={14} />
              </button>
            </div>
            <div className="modal-body" style={{ display: 'flex', gap: 10, justifyContent: 'center' }}>
              <button className="btn btn-primary" onClick={() => handleExportConfirm('csv')}>
                <Download size={14} /> {t(language, 'csvFile')}
              </button>
              <button className="btn btn-success" onClick={() => handleExportConfirm('xlsx')}>
                <FileSpreadsheet size={14} /> {t(language, 'excelFile')}
              </button>
            </div>
          </div>
        </div>
      )}

      {toast && (
        <div
          style={{
            position: 'fixed',
            bottom: 36,
            right: 16,
            zIndex: 1500,
            background: 'var(--bg-elevated)',
            border: '1px solid var(--border-strong)',
            padding: '8px 14px',
            borderRadius: 6,
            boxShadow: '0 8px 24px rgba(0,0,0,0.45)',
          }}
        >
          {toast}
        </div>
      )}
    </div>
  );
}
