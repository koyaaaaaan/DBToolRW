import React, { useEffect, useRef } from 'react';
import Editor, { OnMount } from '@monaco-editor/react';
import { AlignLeft, Info } from 'lucide-react';
import { ColumnDef, DbKind, LanguageCode, TableInfo } from '../types/db';
import { t } from '../i18n';
import { DB_SPEC_MAP } from '../constants/databases';

interface SqlEditorPaneProps {
  language: LanguageCode;
  dbKind: DbKind;
  value: string;
  onChange: (val: string) => void;
  onFormat: () => void;
  onExplain: () => void;
  onRunShortcut: () => void;
  tables: TableInfo[];
  activeTable?: string;
  activeTableColumns?: ColumnDef[];
}

const SQL_KEYWORDS = [
  'SELECT', 'FROM', 'WHERE', 'AND', 'OR', 'NOT', 'IN', 'IS', 'NULL', 'LIKE',
  'ORDER BY', 'GROUP BY', 'HAVING', 'LIMIT', 'OFFSET', 'INNER JOIN', 'LEFT JOIN',
  'RIGHT JOIN', 'ON', 'AS', 'DISTINCT', 'COUNT', 'SUM', 'AVG', 'MIN', 'MAX',
  'INSERT INTO', 'VALUES', 'UPDATE', 'SET', 'DELETE FROM', 'CREATE TABLE',
  'ALTER TABLE', 'DROP TABLE', 'BEGIN', 'COMMIT', 'ROLLBACK', 'EXPLAIN',
];

export const SqlEditorPane: React.FC<SqlEditorPaneProps> = ({
  language,
  dbKind,
  value,
  onChange,
  onFormat,
  onExplain,
  onRunShortcut,
  tables,
  activeTable,
  activeTableColumns,
}) => {
  const disposableRef = useRef<{ dispose: () => void } | null>(null);
  const monacoRef = useRef<typeof import('monaco-editor') | null>(null);
  const dataRef = useRef({ tables, activeTable, activeTableColumns });
  dataRef.current = { tables, activeTable, activeTableColumns };

  const spec = DB_SPEC_MAP[dbKind];
  const editorLang = spec.supportsSql ? 'sql' : 'json';

  const registerCompletions = (monaco: typeof import('monaco-editor')) => {
    disposableRef.current?.dispose();
    disposableRef.current = monaco.languages.registerCompletionItemProvider('sql', {
      provideCompletionItems: (model, position) => {
        const word = model.getWordUntilPosition(position);
        const range = {
          startLineNumber: position.lineNumber,
          endLineNumber: position.lineNumber,
          startColumn: word.startColumn,
          endColumn: word.endColumn,
        };
        const suggestions: import('monaco-editor').languages.CompletionItem[] = [];
        for (const kw of SQL_KEYWORDS) {
          suggestions.push({
            label: kw,
            kind: monaco.languages.CompletionItemKind.Keyword,
            insertText: kw,
            range,
          });
        }
        for (const tbl of dataRef.current.tables) {
          suggestions.push({
            label: tbl.name,
            kind: monaco.languages.CompletionItemKind.Struct,
            detail: tbl.comment || tbl.tableType || 'TABLE',
            insertText: tbl.name,
            range,
          });
        }
        for (const col of dataRef.current.activeTableColumns ?? []) {
          suggestions.push({
            label: col.name,
            kind: monaco.languages.CompletionItemKind.Field,
            detail: `${col.dataType}${col.isPrimaryKey ? ' PK' : ''}${col.comment ? ` — ${col.comment}` : ''}`,
            insertText: col.name,
            range,
          });
        }
        return { suggestions };
      },
    });
  };

  useEffect(() => {
    return () => {
      disposableRef.current?.dispose();
    };
  }, []);

  const handleMount: OnMount = (editor, monaco) => {
    monacoRef.current = monaco;
    registerCompletions(monaco);
    editor.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.Enter, () => {
      onRunShortcut();
    });
  };

  return (
    <div className="editor-pane">
      <div className="editor-toolbar">
        <button type="button" className="btn btn-sm" onClick={onFormat}>
          <AlignLeft size={12} /> {t(language, 'formatSql')}
        </button>
        <button type="button" className="btn btn-sm" onClick={onExplain}>
          <Info size={12} /> {t(language, 'explain')}
        </button>
        {activeTable && (
          <span className="badge badge-blue" style={{ marginLeft: 4 }}>
            {activeTable}
          </span>
        )}
        <span style={{ marginLeft: 'auto', color: 'var(--text-muted)', fontSize: 11 }}>
          Ctrl+Enter: {t(language, 'runSql')} | {t(language, 'tabLimitWarning')}
        </span>
      </div>
      <div style={{ flex: 1, minHeight: 0 }}>
        <Editor
          height="100%"
          language={editorLang}
          theme="vs-dark"
          value={value}
          onChange={(v) => onChange(v ?? '')}
          onMount={handleMount}
          options={{
            minimap: { enabled: false },
            fontSize: 13,
            fontFamily: "'Cascadia Code', 'JetBrains Mono', Consolas, monospace",
            scrollBeyondLastLine: false,
            wordWrap: 'on',
            automaticLayout: true,
            quickSuggestions: true,
            suggestOnTriggerCharacters: true,
          }}
        />
      </div>
    </div>
  );
};
