import React, { useEffect, useMemo, useRef, useState } from 'react';
import { CellValue, ColumnDef, LanguageCode } from '../types/db';
import { t } from '../i18n';
import { cellToDisplayString } from '../utils/dataIo';
import { buildWhereSnippet } from '../utils/sqlHelpers';

interface DataGridProps {
  language: LanguageCode;
  columns: ColumnDef[];
  rows: CellValue[][];
  isReadonly: boolean;
  dirtyInserts: Set<number>;
  dirtyUpdates: Map<number, Set<number>>;
  dirtyDeletes: Set<number>;
  onCellEdit: (rowIdx: number, colIdx: number, value: CellValue) => void;
  onAddRows: (insertAt: number, count: number) => void;
  onDeleteRows: (rowIndices: number[]) => void;
  onPasteRows: (insertAt: number, parsedRows: string[][]) => void;
  onAppendWhere: (whereClause: string) => void;
  onOpenNested: (rowIdx: number, colIdx: number, colName: string, json: unknown) => void;
  onDownloadBinary: (colName: string, base64: string) => void;
}

interface CellCoord {
  row: number;
  col: number;
}

export const DataGrid: React.FC<DataGridProps> = ({
  language,
  columns,
  rows,
  isReadonly,
  dirtyInserts,
  dirtyUpdates,
  dirtyDeletes,
  onCellEdit,
  onAddRows,
  onDeleteRows,
  onPasteRows,
  onAppendWhere,
  onOpenNested,
  onDownloadBinary,
}) => {
  const containerRef = useRef<HTMLDivElement>(null);
  const [focusCell, setFocusCell] = useState<CellCoord | null>(null);
  // Range selection is ONLY created/extended with Shift + Arrow keys (per spec)
  const [selectionAnchor, setSelectionAnchor] = useState<CellCoord | null>(null);
  const [selectionEnd, setSelectionEnd] = useState<CellCoord | null>(null);
  const [selectedRows, setSelectedRows] = useState<Set<number>>(new Set());
  const [editingCell, setEditingCell] = useState<CellCoord | null>(null);
  const [editDraft, setEditDraft] = useState('');
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number; row: number; col: number } | null>(null);

  useEffect(() => {
    const close = () => setCtxMenu(null);
    window.addEventListener('click', close);
    return () => window.removeEventListener('click', close);
  }, []);

  const selectedCells = useMemo<CellCoord[]>(() => {
    if (selectionAnchor && selectionEnd) {
      const r1 = Math.min(selectionAnchor.row, selectionEnd.row);
      const r2 = Math.max(selectionAnchor.row, selectionEnd.row);
      const c1 = Math.min(selectionAnchor.col, selectionEnd.col);
      const c2 = Math.max(selectionAnchor.col, selectionEnd.col);
      const list: CellCoord[] = [];
      for (let r = r1; r <= r2; r++) {
        for (let c = c1; c <= c2; c++) {
          list.push({ row: r, col: c });
        }
      }
      return list;
    }
    return focusCell ? [focusCell] : [];
  }, [focusCell, selectionAnchor, selectionEnd]);

  const selectedCellSet = useMemo(() => {
    const s = new Set<string>();
    for (const c of selectedCells) s.add(`${c.row}:${c.col}`);
    return s;
  }, [selectedCells]);

  const commitEdit = () => {
    if (!editingCell) return;
    const { row, col } = editingCell;
    const val: CellValue = editDraft === 'NULL' ? null : editDraft;
    onCellEdit(row, col, val);
    setEditingCell(null);
  };

  const handleCopyCells = async () => {
    const coords = selectedCells;
    if (coords.length === 0) return;
    const byRow = new Map<number, string[]>();
    for (const c of coords) {
      const list = byRow.get(c.row) ?? [];
      list.push(cellToDisplayString(rows[c.row]?.[c.col] ?? null));
      byRow.set(c.row, list);
    }
    const text = Array.from(byRow.entries())
      .sort((a, b) => a[0] - b[0])
      .map(([, vals]) => vals.join('\t'))
      .join('\n');
    await navigator.clipboard.writeText(text);
  };

  const handleCopyRows = async () => {
    const rList =
      selectedRows.size > 0
        ? Array.from(selectedRows).sort((a, b) => a - b)
        : focusCell
          ? [focusCell.row]
          : [];
    if (rList.length === 0) return;
    const text = rList
      .map((r) => (rows[r] ?? []).map((v) => cellToDisplayString(v)).join('\t'))
      .join('\n');
    await navigator.clipboard.writeText(text);
  };

  const handlePasteRows = async () => {
    if (isReadonly) return;
    const text = await navigator.clipboard.readText();
    if (!text) return;
    const parsed = text
      .split(/\r?\n/)
      .filter((l) => l.length > 0)
      .map((l) => l.split('\t'));
    const at = focusCell ? focusCell.row + 1 : rows.length;
    onPasteRows(at, parsed);
  };

  const handleAppendWhere = () => {
    const snippet = buildWhereSnippet(columns, rows, selectedCells);
    if (snippet) onAppendWhere(snippet);
  };

  const handleKeyDown = (e: React.KeyboardEvent) => {
    if (editingCell) {
      if (e.key === 'Enter') {
        e.preventDefault();
        commitEdit();
      } else if (e.key === 'Escape') {
        setEditingCell(null);
      }
      return;
    }

    const ctrl = e.ctrlKey || e.metaKey;
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      handleCopyRows();
      return;
    }
    if (ctrl && e.shiftKey && e.key.toLowerCase() === 'v') {
      e.preventDefault();
      handlePasteRows();
      return;
    }
    if (ctrl && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      handleCopyCells();
      return;
    }
    if (ctrl && e.key.toLowerCase() === 'e') {
      e.preventDefault();
      handleAppendWhere();
      return;
    }

    if (['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(e.key)) {
      if (rows.length === 0 || columns.length === 0) return;
      e.preventDefault();
      const current = focusCell ?? { row: 0, col: 0 };
      const base = e.shiftKey && selectionEnd ? selectionEnd : current;
      let nr = base.row;
      let nc = base.col;
      if (e.key === 'ArrowUp') nr = Math.max(0, base.row - 1);
      if (e.key === 'ArrowDown') nr = Math.min(rows.length - 1, base.row + 1);
      if (e.key === 'ArrowLeft') nc = Math.max(0, base.col - 1);
      if (e.key === 'ArrowRight') nc = Math.min(columns.length - 1, base.col + 1);

      if (e.shiftKey) {
        // Strict spec: Cell range selection ONLY via Shift + Arrow keys
        if (!selectionAnchor) setSelectionAnchor(current);
        setSelectionEnd({ row: nr, col: nc });
      } else {
        setFocusCell({ row: nr, col: nc });
        setSelectionAnchor(null);
        setSelectionEnd(null);
      }
    }
  };

  const targetRowIndices =
    selectedRows.size > 0
      ? Array.from(selectedRows).sort((a, b) => a - b)
      : ctxMenu
        ? [ctxMenu.row]
        : focusCell
          ? [focusCell.row]
          : [];

  const ctxCellVal = ctxMenu ? rows[ctxMenu.row]?.[ctxMenu.col] : null;
  const ctxBinary =
    ctxCellVal && typeof ctxCellVal === 'object' && ctxCellVal.__type === 'binary'
      ? ctxCellVal
      : null;

  return (
    <div
      ref={containerRef}
      className="grid-scroll"
      tabIndex={0}
      onKeyDown={handleKeyDown}
      style={{ outline: 'none' }}
    >
      <table className="data-grid">
        <thead>
          <tr>
            <th style={{ width: 44, textAlign: 'center', position: 'sticky', left: 0, zIndex: 3 }}>
              #
            </th>
            {columns.map((col, ci) => (
              <th key={ci} title={`${col.name} (${col.dataType})${col.comment ? `\n${col.comment}` : ''}`}>
                <div style={{ display: 'flex', alignItems: 'center', gap: 5 }}>
                  {col.isPrimaryKey && (
                    <span className="badge badge-amber" style={{ fontSize: 9 }}>
                      PK
                    </span>
                  )}
                  <span>{col.name}</span>
                </div>
                {col.comment && (
                  <div style={{ fontSize: 10, fontWeight: 400, color: 'var(--text-muted)', marginTop: 1 }}>
                    {col.comment}
                  </div>
                )}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, ri) => {
            const rowClasses = [
              dirtyInserts.has(ri) ? 'row-dirty-insert' : '',
              dirtyDeletes.has(ri) ? 'row-dirty-delete' : '',
              selectedRows.has(ri) ? 'row-selected' : '',
            ]
              .filter(Boolean)
              .join(' ');
            return (
              <tr key={ri} className={rowClasses}>
                <td
                  className="row-num"
                  onClick={(e) => {
                    setSelectedRows((prev) => {
                      const next = new Set(e.ctrlKey || e.shiftKey ? prev : []);
                      if (e.shiftKey && prev.size > 0) {
                        const min = Math.min(...Array.from(prev), ri);
                        const max = Math.max(...Array.from(prev), ri);
                        for (let i = min; i <= max; i++) next.add(i);
                      } else if (next.has(ri)) {
                        next.delete(ri);
                      } else {
                        next.add(ri);
                      }
                      return next;
                    });
                    setFocusCell({ row: ri, col: 0 });
                    setSelectionAnchor(null);
                    setSelectionEnd(null);
                  }}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    if (!selectedRows.has(ri)) setSelectedRows(new Set([ri]));
                    setCtxMenu({ x: e.clientX, y: e.clientY, row: ri, col: 0 });
                  }}
                >
                  {ri + 1}
                </td>
                {columns.map((col, ci) => {
                  const val = row[ci] ?? null;
                  const isBin =
                    (val && typeof val === 'object' && val.__type === 'binary') || !!col.isBinary;
                  const isNested = val && typeof val === 'object' && val.__type === 'nested';
                  const isNull = val === null || val === undefined;
                  const isSelected = selectedCellSet.has(`${ri}:${ci}`);
                  const isDirty = dirtyUpdates.get(ri)?.has(ci) ?? false;
                  const isEditing = editingCell?.row === ri && editingCell?.col === ci;

                  return (
                    <td
                      key={ci}
                      className={[
                        isSelected ? 'cell-selected' : '',
                        isDirty ? 'cell-dirty' : '',
                        isNull ? 'cell-null' : '',
                        isBin && !isNull ? 'cell-binary' : '',
                        isNested ? 'cell-nested' : '',
                      ]
                        .filter(Boolean)
                        .join(' ')}
                      onClick={() => {
                        // Clicking only focuses single cell (range selection requires Shift + Arrow keys!)
                        setFocusCell({ row: ri, col: ci });
                        setSelectionAnchor(null);
                        setSelectionEnd(null);
                        setSelectedRows(new Set());
                        if (isNested && val && typeof val === 'object' && val.__type === 'nested') {
                          onOpenNested(ri, ci, col.name, val.json);
                        }
                      }}
                      onDoubleClick={() => {
                        if (isReadonly || isBin) return;
                        if (isNested && val && typeof val === 'object' && val.__type === 'nested') {
                          onOpenNested(ri, ci, col.name, val.json);
                          return;
                        }
                        setEditingCell({ row: ri, col: ci });
                        setEditDraft(isNull ? '' : cellToDisplayString(val));
                      }}
                      onContextMenu={(e) => {
                        e.preventDefault();
                        if (!selectedCellSet.has(`${ri}:${ci}`)) {
                          setFocusCell({ row: ri, col: ci });
                          setSelectionAnchor(null);
                          setSelectionEnd(null);
                        }
                        setCtxMenu({ x: e.clientX, y: e.clientY, row: ri, col: ci });
                      }}
                    >
                      {isEditing ? (
                        <input
                          autoFocus
                          value={editDraft}
                          onChange={(e) => setEditDraft(e.target.value)}
                          onBlur={commitEdit}
                          style={{
                            width: '100%',
                            background: 'var(--bg-input)',
                            border: '1px solid var(--accent)',
                            color: 'var(--text-primary)',
                            padding: '1px 3px',
                            outline: 'none',
                          }}
                        />
                      ) : isNull ? (
                        'NULL'
                      ) : isBin ? (
                        '*binary*'
                      ) : isNested ? (
                        `{JSON} ${cellToDisplayString(val).slice(0, 60)}`
                      ) : (
                        cellToDisplayString(val)
                      )}
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>

      {ctxMenu && (
        <div
          className="ctx-menu"
          style={{ left: Math.min(ctxMenu.x, window.innerWidth - 260), top: Math.min(ctxMenu.y, window.innerHeight - 320) }}
          onClick={(e) => e.stopPropagation()}
        >
          {ctxBinary && ctxBinary.base64 && (
            <>
              <div
                className="ctx-item"
                onClick={() => {
                  onDownloadBinary(columns[ctxMenu.col]?.name ?? 'binary', ctxBinary.base64!);
                  setCtxMenu(null);
                }}
              >
                <span>{t(language, 'binaryDownload')} ({ctxBinary.size} B)</span>
              </div>
              <div className="ctx-sep" />
            </>
          )}
          <div
            className={`ctx-item ${isReadonly ? 'disabled' : ''}`}
            onClick={() => {
              if (isReadonly) return;
              onAddRows(rows.length, 1);
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'addRow')}</span>
          </div>
          <div
            className={`ctx-item ${isReadonly || targetRowIndices.length === 0 ? 'disabled' : ''}`}
            onClick={() => {
              if (isReadonly || targetRowIndices.length === 0) return;
              onDeleteRows([ctxMenu.row]);
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'deleteRow')}</span>
          </div>
          <div
            className={`ctx-item ${isReadonly || targetRowIndices.length === 0 ? 'disabled' : ''}`}
            onClick={() => {
              if (isReadonly || targetRowIndices.length === 0) return;
              const maxRow = Math.max(...targetRowIndices);
              onAddRows(maxRow + 1, targetRowIndices.length);
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'addRowsBelow', { count: targetRowIndices.length || 1 })}</span>
          </div>
          <div
            className={`ctx-item ${isReadonly || targetRowIndices.length === 0 ? 'disabled' : ''}`}
            onClick={() => {
              if (isReadonly || targetRowIndices.length === 0) return;
              onDeleteRows(targetRowIndices);
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'deleteSelectedRows')} ({targetRowIndices.length})</span>
          </div>
          <div className="ctx-sep" />
          <div
            className="ctx-item"
            onClick={() => {
              handleCopyRows();
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'copyRows')}</span>
            <span className="kbd">Ctrl+Shift+C</span>
          </div>
          <div
            className={`ctx-item ${isReadonly ? 'disabled' : ''}`}
            onClick={() => {
              if (!isReadonly) handlePasteRows();
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'pasteRows')}</span>
            <span className="kbd">Ctrl+Shift+V</span>
          </div>
          <div
            className="ctx-item"
            onClick={() => {
              handleCopyCells();
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'copyCell')}</span>
            <span className="kbd">Ctrl+C</span>
          </div>
          <div className="ctx-sep" />
          <div
            className="ctx-item"
            onClick={() => {
              handleAppendWhere();
              setCtxMenu(null);
            }}
          >
            <span>{t(language, 'appendWhere')}</span>
            <span className="kbd">Ctrl+E</span>
          </div>
        </div>
      )}
    </div>
  );
};
