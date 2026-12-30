import { useVirtualizer } from '@tanstack/react-virtual';
import {
  Check,
  ChevronDown,
  Copy,
  Download,
  FileText,
  Search,
  Trash2,
  X,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { cn } from '../../components/ui/cn';
import {
  Button,
  EmptyState,
  PageHeader,
  SegmentedControl,
  TextInput,
} from '../../components/ui/primitives';
import { detectDirection, splitBidiRuns } from '../../shared/bidi';
import type { StudioStrings } from '../../shared/i18n';
import {
  deleteHistoryItem,
  exportHistory,
  listHistory,
  restoreHistoryItem,
} from '../../shared/ipc';
import type {
  HistoryExportFormat,
  HistoryItem,
  HistoryLanguage,
  InjectionMode,
  PipelineState,
  UiLanguage,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface HistoryViewProps {
  pipelineState: PipelineState;
  strings: StudioStrings;
  uiLanguage: UiLanguage;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const HISTORY_PAGE_SIZE = 200;
const PREVIEW_MAX_CHARS = 160;

type LanguageFilter = 'all' | HistoryLanguage;
type DateBucket = 'today' | 'yesterday' | 'earlier';

type VirtualRow =
  | { kind: 'header'; key: string; bucket: DateBucket; count: number }
  | { kind: 'item'; key: string; item: HistoryItem };

function classifyDateBucket(
  createdAtMs: number,
  startOfToday: number,
  startOfYesterday: number,
): DateBucket {
  if (createdAtMs >= startOfToday) return 'today';
  if (createdAtMs >= startOfYesterday) return 'yesterday';
  return 'earlier';
}

function triggerTextDownload(
  filename: string,
  content: string,
  mime: string,
): void {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function HistoryView({
  pipelineState,
  strings,
  uiLanguage,
  onPushToast,
}: HistoryViewProps) {
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [langFilter, setLangFilter] = useState<LanguageFilter>('all');
  const [items, setItems] = useState<HistoryItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadingMore, setLoadingMore] = useState(false);
  const [hasMore, setHasMore] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [exportOpen, setExportOpen] = useState(false);
  const [exporting, setExporting] = useState<HistoryExportFormat | null>(null);

  const listParentRef = useRef<HTMLDivElement | null>(null);
  const exportMenuRef = useRef<HTMLDivElement | null>(null);
  const fetchSeqRef = useRef<number>(0);
  const copiedTimerRef = useRef<number | null>(null);
  const prevPipelineStateRef = useRef<PipelineState>(pipelineState);
  const loadingMoreRef = useRef<boolean>(false);

  useEffect(() => {
    const id = window.setTimeout(() => setDebouncedQuery(searchInput), 80);
    return () => window.clearTimeout(id);
  }, [searchInput]);

  useEffect(() => {
    return () => {
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
        copiedTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!exportOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (
        exportMenuRef.current &&
        !exportMenuRef.current.contains(e.target as Node)
      ) {
        setExportOpen(false);
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setExportOpen(false);
    };
    window.addEventListener('mousedown', onPointerDown);
    window.addEventListener('keydown', onKeyDown);
    return () => {
      window.removeEventListener('mousedown', onPointerDown);
      window.removeEventListener('keydown', onKeyDown);
    };
  }, [exportOpen]);

  const fetchItems = useCallback(async () => {
    const seq = ++fetchSeqRef.current;
    loadingMoreRef.current = false;
    setLoading(true);
    setLoadingMore(false);
    try {
      const result = await listHistory({
        query: debouncedQuery.trim() || undefined,
        language: langFilter,
        limit: HISTORY_PAGE_SIZE,
        offset: 0,
      });
      if (seq !== fetchSeqRef.current) return;
      setItems(result);
      setHasMore(result.length >= HISTORY_PAGE_SIZE);
    } catch (err) {
      if (seq !== fetchSeqRef.current) return;
      onPushToast({
        tone: 'warning',
        message: err instanceof Error ? err.message : 'Failed to load history',
      });
    } finally {
      if (seq === fetchSeqRef.current) {
        setLoading(false);
      }
    }
  }, [debouncedQuery, langFilter, onPushToast]);

  const fetchMoreItems = useCallback(async () => {
    if (!hasMore || loadingMoreRef.current || loading) return;
    const seq = fetchSeqRef.current;
    loadingMoreRef.current = true;
    setLoadingMore(true);
    try {
      const result = await listHistory({
        query: debouncedQuery.trim() || undefined,
        language: langFilter,
        limit: HISTORY_PAGE_SIZE,
        offset: items.length,
      });
      if (seq !== fetchSeqRef.current) return;
      setHasMore(result.length >= HISTORY_PAGE_SIZE);
      if (result.length > 0) {
        setItems((prev) => {
          const seen = new Set(prev.map((x) => x.id));
          const merged = [...prev];
          for (const item of result) {
            if (!seen.has(item.id)) {
              seen.add(item.id);
              merged.push(item);
            }
          }
          return merged;
        });
      }
    } catch {
      // Ignore transient pagination errors
    } finally {
      if (seq === fetchSeqRef.current) {
        loadingMoreRef.current = false;
        setLoadingMore(false);
      }
    }
  }, [debouncedQuery, hasMore, items.length, langFilter, loading]);

  useEffect(() => {
    void fetchItems();
  }, [fetchItems]);

  // Refresh history cleanly when a dictation session completes
  useEffect(() => {
    const prev = prevPipelineStateRef.current;
    prevPipelineStateRef.current = pipelineState;
    if (
      (prev === 'listening' || prev === 'speaking' || prev === 'processing') &&
      pipelineState === 'idle'
    ) {
      void fetchItems();
    }
  }, [pipelineState, fetchItems]);

  const handleListScroll = useCallback(() => {
    const el = listParentRef.current;
    if (!el || !hasMore || loadingMoreRef.current || loading) return;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 300) {
      void fetchMoreItems();
    }
  }, [fetchMoreItems, hasMore, loading]);

  const rows = useMemo<VirtualRow[]>(() => {
    const now = new Date();
    const startOfToday = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate(),
    ).getTime();
    const startOfYesterday = startOfToday - 86_400_000;

    const buckets: Record<DateBucket, HistoryItem[]> = {
      today: [],
      yesterday: [],
      earlier: [],
    };
    for (const item of items) {
      buckets[
        classifyDateBucket(item.createdAtMs, startOfToday, startOfYesterday)
      ].push(item);
    }
    const flat: VirtualRow[] = [];
    (['today', 'yesterday', 'earlier'] as const).forEach((bucket) => {
      const list = buckets[bucket];
      if (list.length === 0) return;
      flat.push({
        kind: 'header',
        key: `hdr-${bucket}`,
        bucket,
        count: list.length,
      });
      for (const item of list) {
        flat.push({ kind: 'item', key: item.id, item });
      }
    });
    return flat;
  }, [items]);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => listParentRef.current,
    getItemKey: (index) => rows[index]?.key ?? index,
    estimateSize: (index) => (rows[index]?.kind === 'header' ? 36 : 82),
    overscan: 8,
  });

  const selectedItem = useMemo(
    () => items.find((i) => i.id === selectedId) ?? null,
    [items, selectedId],
  );

  const handleCopyItem = async (item: HistoryItem) => {
    try {
      await navigator.clipboard.writeText(item.formattedText);
      setCopiedId(item.id);
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
      copiedTimerRef.current = window.setTimeout(() => {
        copiedTimerRef.current = null;
        setCopiedId((cur) => (cur === item.id ? null : cur));
      }, 1500);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const handleDeleteItem = async (item: HistoryItem) => {
    setItems((prev) => prev.filter((x) => x.id !== item.id));
    if (selectedId === item.id) setSelectedId(null);

    try {
      await deleteHistoryItem(item.id);
      onPushToast(
        {
          tone: 'info',
          message: strings.history.deletedToast,
          actionLabel: strings.history.undo,
          onAction: () => {
            void restoreHistoryItem(item.id)
              .then((restored) => {
                setItems((prev) =>
                  [restored, ...prev].sort(
                    (a, b) => b.createdAtMs - a.createdAtMs,
                  ),
                );
              })
              .catch(() => {
                void fetchItems();
              });
          },
        },
        6000,
      );
    } catch (err) {
      void fetchItems();
      onPushToast({
        tone: 'warning',
        message: err instanceof Error ? err.message : 'Failed to delete item',
      });
    }
  };

  const handleExport = async (format: HistoryExportFormat) => {
    setExportOpen(false);
    setExporting(format);
    try {
      const payload = await exportHistory(format, {
        query: debouncedQuery.trim() || undefined,
        language: langFilter,
      });
      const mime =
        format === 'json'
          ? 'application/json;charset=utf-8'
          : format === 'md'
            ? 'text/markdown;charset=utf-8'
            : 'text/plain;charset=utf-8';
      const stamp = new Date().toISOString().slice(0, 10);
      triggerTextDownload(`btype-history-${stamp}.${format}`, payload, mime);
      onPushToast({
        tone: 'success',
        message: strings.history.exportedToast(items.length, format),
      });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message: err instanceof Error ? err.message : 'Export failed',
      });
    } finally {
      setExporting(null);
    }
  };

  const filterOptions = useMemo(
    () =>
      [
        { value: 'all' as LanguageFilter, label: strings.history.filterAll },
        { value: 'fa' as LanguageFilter, label: strings.history.filterFa },
        { value: 'en' as LanguageFilter, label: strings.history.filterEn },
        {
          value: 'mixed' as LanguageFilter,
          label: strings.history.filterMixed,
        },
      ] as const,
    [strings.history],
  );

  const exportFormats = useMemo<
    ReadonlyArray<{ id: HistoryExportFormat; label: string }>
  >(
    () => [
      { id: 'txt', label: strings.history.exportTxt },
      { id: 'md', label: strings.history.exportMd },
      { id: 'json', label: strings.history.exportJson },
    ],
    [strings.history.exportTxt, strings.history.exportMd, strings.history.exportJson],
  );

  const searchDir = searchInput.trim()
    ? detectDirection(searchInput, 'ltr')
    : undefined;

  const formatLangLabel = (lang: string): string => {
    if (lang === 'fa') return strings.history.filterFa;
    if (lang === 'en') return strings.history.filterEn;
    if (lang === 'mixed') return strings.history.filterMixed;
    return lang;
  };

  const formatInjectionLabel = (mode: string): string => {
    if (
      mode === 'auto_type' ||
      mode === 'clipboard_safe' ||
      mode === 'overlay_only'
    ) {
      return strings.injectionModes[mode as InjectionMode].label;
    }
    return mode;
  };

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      <PageHeader
        title={strings.history.title}
        meta={
          items.length > 0 ? strings.history.countLabel(items.length) : undefined
        }
        actions={
          <div ref={exportMenuRef} className="relative">
            <Button
              variant="secondary"
              size="sm"
              disabled={items.length === 0 || exporting !== null}
              onClick={() => setExportOpen((v) => !v)}
              aria-expanded={exportOpen}
              aria-haspopup="menu"
            >
              <Download className="size-3.5" strokeWidth={1.6} />
              <span>{strings.history.exportBtn}</span>
              <ChevronDown className="size-3.5 text-fg-muted" strokeWidth={1.6} />
            </Button>

            {exportOpen ? (
              <div
                role="menu"
                className="absolute end-0 top-10 z-20 flex w-44 flex-col rounded-xl border border-hairline bg-elevated p-1 [box-shadow:var(--shadow-popover)]"
              >
                {exportFormats.map((fmt) => (
                  <button
                    key={fmt.id}
                    type="button"
                    role="menuitem"
                    onClick={() => void handleExport(fmt.id)}
                    className="flex h-8 cursor-pointer items-center rounded-lg px-2.5 text-start text-[13px] text-fg-secondary transition-colors hover:bg-raised hover:text-fg"
                  >
                    {fmt.label}
                  </button>
                ))}
              </div>
            ) : null}
          </div>
        }
      />

      {/* Search & Language Filter Bar */}
      <div className="flex shrink-0 flex-wrap items-center gap-3 border-b border-hairline bg-surface px-6 py-3">
        <div className="relative min-w-52 flex-1">
          <Search
            strokeWidth={1.6}
            className="pointer-events-none absolute start-3 top-1/2 size-4 -translate-y-1/2 text-fg-muted"
          />
          <TextInput
            type="text"
            dir={searchDir}
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
            placeholder={strings.history.searchPlaceholder}
            className="ps-9 pe-8"
          />
          {searchInput ? (
            <button
              type="button"
              onClick={() => setSearchInput('')}
              aria-label={strings.history.clearSearch}
              className="absolute end-2.5 top-1/2 -translate-y-1/2 cursor-pointer rounded p-0.5 text-fg-muted transition-colors hover:text-fg"
            >
              <X className="size-3.5" strokeWidth={1.6} />
            </button>
          ) : null}
        </div>

        <SegmentedControl
          value={langFilter}
          options={filterOptions}
          onChange={setLangFilter}
          aria-label={strings.history.title}
        />
      </div>

      {/* Flat Hairline-Divided Split: Virtualized List + Detail Inspector */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <div
          ref={listParentRef}
          onScroll={handleListScroll}
          className="flex-1 overflow-y-auto px-6 py-2"
        >
          {loading && items.length === 0 ? (
            <div className="flex h-44 items-center justify-center text-[13px] text-fg-muted">
              {strings.history.loading}
            </div>
          ) : rows.length === 0 ? (
            <EmptyState
              icon={<FileText className="size-6" strokeWidth={1.5} />}
              title={strings.history.emptyTitle}
              description={strings.history.emptyDesc}
            />
          ) : (
            <div
              style={{
                height: `${virtualizer.getTotalSize()}px`,
                width: '100%',
                position: 'relative',
              }}
            >
              {virtualizer.getVirtualItems().map((vRow) => {
                const row = rows[vRow.index];
                if (!row) return null;

                if (row.kind === 'header') {
                  return (
                    <div
                      key={row.key}
                      style={{
                        position: 'absolute',
                        top: 0,
                        insetInlineStart: 0,
                        width: '100%',
                        height: `${vRow.size}px`,
                        transform: `translateY(${vRow.start}px)`,
                      }}
                      className="flex items-end justify-between pb-1.5 pt-3 text-[12px] font-medium text-fg-muted"
                    >
                      <span>{strings.history[row.bucket]}</span>
                      <span className="font-mono-tech text-[11.5px]">
                        {strings.common.formatNumber(row.count)}
                      </span>
                    </div>
                  );
                }

                const { item } = row;
                const previewText =
                  item.formattedText.length > PREVIEW_MAX_CHARS
                    ? item.formattedText.slice(0, PREVIEW_MAX_CHARS)
                    : item.formattedText;
                const dir = detectDirection(previewText, item.language);
                const isSelected = selectedId === item.id;
                const isCopied = copiedId === item.id;

                return (
                  <div
                    key={row.key}
                    style={{
                      position: 'absolute',
                      top: 0,
                      insetInlineStart: 0,
                      width: '100%',
                      height: `${vRow.size}px`,
                      transform: `translateY(${vRow.start}px)`,
                    }}
                    className="py-0.5"
                  >
                    <div
                      role="button"
                      tabIndex={0}
                      onClick={() =>
                        setSelectedId((cur) =>
                          cur === item.id ? null : item.id,
                        )
                      }
                      onKeyDown={(e) => {
                        if (e.key === 'Enter' || e.key === ' ') {
                          e.preventDefault();
                          setSelectedId((cur) =>
                            cur === item.id ? null : item.id,
                          );
                        }
                      }}
                      className={cn(
                        'group flex h-full w-full cursor-pointer flex-col justify-between px-3.5 py-2.5 transition-[background-color,border-color] duration-150',
                        isSelected
                          ? 'rounded-lg border border-strong bg-raised'
                          : 'border-b border-hairline bg-transparent hover:bg-surface',
                      )}
                    >
                      <p
                        dir={dir}
                        className={cn(
                          'bidi-plaintext truncate w-full text-[13.5px] leading-relaxed text-fg',
                          dir === 'rtl' && 'font-fa',
                          uiLanguage === 'fa' ? 'text-right' : 'text-left',
                        )}
                      >
                        {splitBidiRuns(previewText, dir).map(
                          (run, idx) =>
                            run.isolate ? (
                              <bdi key={idx} dir={run.dir}>
                                {run.text}
                              </bdi>
                            ) : (
                              <span key={idx}>{run.text}</span>
                            ),
                        )}
                      </p>

                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-2 font-mono-tech text-[11.5px] text-fg-muted">
                          <bdi dir="ltr">
                            {strings.common.formatTimeShort(item.createdAtMs)}
                          </bdi>
                          <span aria-hidden="true">·</span>
                          <span>
                            {strings.common.formatDuration(item.durationMs)}
                          </span>
                          <span aria-hidden="true">·</span>
                          <span>{strings.studio.wordsCount(item.wordCount)}</span>
                          <span aria-hidden="true">·</span>
                          <span>{formatLangLabel(item.language)}</span>
                        </div>

                        <div
                          className="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity duration-150 group-focus-within:opacity-100 group-hover:opacity-100"
                          onClick={(e) => e.stopPropagation()}
                        >
                          <Button
                            variant="ghost"
                            size="icon"
                            className="size-6"
                            title={strings.history.copyText}
                            onClick={() => void handleCopyItem(item)}
                          >
                            {isCopied ? (
                              <Check
                                className="size-3.5 text-ok"
                                strokeWidth={1.6}
                              />
                            ) : (
                              <Copy className="size-3.5" strokeWidth={1.6} />
                            )}
                          </Button>
                          <Button
                            variant="ghost"
                            size="icon"
                            className="size-6 hover:text-danger"
                            title={strings.history.deleteItem}
                            onClick={() => void handleDeleteItem(item)}
                          >
                            <Trash2 className="size-3.5" strokeWidth={1.6} />
                          </Button>
                        </div>
                      </div>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
          {loadingMore ? (
            <div className="flex items-center justify-center py-3 text-[12px] text-fg-muted">
              {strings.history.loading}
            </div>
          ) : null}
        </div>

        {/* Clean Hairline-Separated Detail Inspector (Zero Nested Cards) */}
        {selectedItem ? (
          <aside className="flex w-80 shrink-0 flex-col justify-between border-s border-hairline bg-surface">
            <div className="flex h-11 shrink-0 items-center justify-between border-b border-hairline px-4">
              <span className="text-[13px] font-medium text-fg-secondary">
                {strings.history.detailsTitle}
              </span>
              <Button
                variant="ghost"
                size="icon"
                className="size-7"
                aria-label={strings.history.closeDetails}
                onClick={() => setSelectedId(null)}
              >
                <X className="size-4" strokeWidth={1.6} />
              </Button>
            </div>

            <div className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4">
              <div className="flex flex-col gap-1.5">
                <span className="text-[12px] font-medium text-fg-muted">
                  {strings.history.formattedLabel}
                </span>
                {(() => {
                  const dir = detectDirection(
                    selectedItem.formattedText,
                    selectedItem.language,
                  );
                  return (
                    <p
                      dir={dir}
                      className={cn(
                        'bidi-plaintext whitespace-pre-wrap text-[14px] leading-[1.75] text-fg',
                        dir === 'rtl' ? 'font-fa text-right' : 'text-left',
                      )}
                    >
                      {splitBidiRuns(selectedItem.formattedText, dir).map(
                        (run, idx) =>
                          run.isolate ? (
                            <bdi key={idx} dir={run.dir}>
                              {run.text}
                            </bdi>
                          ) : (
                            <span key={idx}>{run.text}</span>
                          ),
                      )}
                    </p>
                  );
                })()}
              </div>

              {selectedItem.rawText &&
              selectedItem.rawText !== selectedItem.formattedText ? (
                <div className="flex flex-col gap-1.5 border-t border-hairline pt-4">
                  <span className="text-[12px] font-medium text-fg-muted">
                    {strings.history.rawLabel}
                  </span>
                  <p
                    dir={detectDirection(
                      selectedItem.rawText,
                      selectedItem.language,
                    )}
                    className="bidi-plaintext font-fa whitespace-pre-wrap text-[13px] leading-relaxed text-fg-secondary"
                  >
                    {selectedItem.rawText}
                  </p>
                </div>
              ) : null}

              <dl className="grid grid-cols-2 gap-x-4 gap-y-3 border-t border-hairline pt-4 text-[12px]">
                <div className="flex flex-col gap-0.5">
                  <dt className="text-fg-muted">{strings.history.dateLabel}</dt>
                  <dd className="font-mono-tech text-fg-secondary">
                    <bdi dir="ltr">
                      {strings.common.formatDateShort(selectedItem.createdAtMs)}
                    </bdi>
                  </dd>
                </div>
                <div className="flex flex-col gap-0.5">
                  <dt className="text-fg-muted">
                    {strings.history.durationLabel}
                  </dt>
                  <dd className="font-mono-tech text-fg-secondary">
                    {strings.common.formatDuration(selectedItem.durationMs)}
                  </dd>
                </div>
                <div className="flex flex-col gap-0.5">
                  <dt className="text-fg-muted">
                    {strings.history.outputLabel}
                  </dt>
                  <dd className="text-fg-secondary">
                    {formatInjectionLabel(selectedItem.injectionMode)}
                  </dd>
                </div>
                <div className="flex flex-col gap-0.5">
                  <dt className="text-fg-muted">
                    {strings.history.wordsLabel}
                  </dt>
                  <dd className="font-mono-tech text-fg-secondary">
                    {strings.common.formatNumber(selectedItem.wordCount)}
                  </dd>
                </div>
              </dl>
            </div>

            {/* Footer: Primary Copy on Start, Isolated Destructive Delete on End */}
            <div className="flex shrink-0 items-center justify-between gap-3 border-t border-hairline px-4 py-3">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => void handleCopyItem(selectedItem)}
              >
                {copiedId === selectedItem.id ? (
                  <Check className="size-3.5 text-ok" strokeWidth={1.6} />
                ) : (
                  <Copy className="size-3.5" strokeWidth={1.6} />
                )}
                <span>
                  {copiedId === selectedItem.id
                    ? strings.studio.copied
                    : strings.history.copyText}
                </span>
              </Button>

              <Button
                variant="destructive"
                size="sm"
                onClick={() => void handleDeleteItem(selectedItem)}
              >
                <Trash2 className="size-3.5" strokeWidth={1.6} />
                <span>{strings.history.deleteItem}</span>
              </Button>
            </div>
          </aside>
        ) : null}
      </div>
    </div>
  );
}
