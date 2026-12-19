import { useCallback, useEffect, useId, useState } from "react";
import { Badge, Button, type Tone } from "../../shared/components";
import { formatBytes } from "../../shared/format/bytes";
import { formatCount, formatDate } from "../../shared/format/numbers";
import { messages } from "../../shared/i18n";
import {
  CANDIDATE_SORTS,
  ELIGIBILITIES,
  MAX_SEARCH_LENGTH,
  type Candidate,
  type CandidatePage,
  type CandidateQuery,
  type CandidateSort,
  type CategoryReport,
  type Eligibility,
  type RiskLevel,
  type ScanCategoryId,
  type SortOrder,
} from "../../shared/ipc/scan";
import { fetchScanCandidates } from "./service";

/** Entries per page; the backend caps any request at 100. */
export const CANDIDATE_PAGE_SIZE = 25;
/** Typing pause before the search reaches the backend. */
export const SEARCH_DEBOUNCE_MS = 250;

const DEFAULT_QUERY: CandidateQuery = {
  search: "",
  eligibility: null,
  sort: "size",
  order: "desc",
};

const riskTone: Record<RiskLevel, Tone> = { low: "success", medium: "warning", high: "danger" };

const eligibilityTone: Record<Eligibility, Tone> = {
  eligible: "info",
  needsReview: "warning",
  protected: "danger",
  notVerifiable: "neutral",
};

type SortOption = `${CandidateSort}-${SortOrder}`;

const SORT_OPTIONS: SortOption[] = CANDIDATE_SORTS.flatMap((sort) => [
  `${sort}-desc` as const,
  `${sort}-asc` as const,
]);

const FIELD =
  "min-w-0 rounded-md border border-ridge bg-fjord-deep px-3 py-1.5 text-sm text-snow placeholder:text-mist";

/**
 * Selection by candidate id, owned by the caller so it survives paging,
 * searching, filtering and switching categories.
 */
export interface CandidateSelectionControls {
  isSelected: (id: string) => boolean;
  toggle: (candidate: Candidate) => void;
  /** The plan limit was reached: only deselecting is possible. */
  full: boolean;
}

interface CandidateListProps {
  sessionId: string;
  category: ScanCategoryId;
  /** Totals of the category, used to label the filter options. */
  report?: CategoryReport;
  /** Without it the list is read-only. */
  selection?: CandidateSelectionControls;
}

/** Result of the last finished request, tagged with the request it answers. */
interface Load {
  request: string;
  page: CandidatePage | null;
  failed: boolean;
}

function bytes(value: number | null): string {
  return value === null
    ? messages.scan.candidate.unknown
    : (formatBytes(value) ?? messages.scan.candidate.unknown);
}

function SelectBox({
  candidate,
  selection,
}: {
  candidate: Candidate;
  selection: CandidateSelectionControls;
}) {
  const selected = selection.isSelected(candidate.id);
  const allowed = candidate.cleanup.authorizable && (selected || !selection.full);
  return (
    <input
      type="checkbox"
      checked={selected}
      disabled={!allowed}
      aria-label={messages.cleanupPage.selection.select(candidate.name)}
      onChange={() => selection.toggle(candidate)}
      className="mt-1 size-4 shrink-0 accent-ice disabled:opacity-40"
    />
  );
}

function CandidateRow({
  candidate,
  selection,
}: {
  candidate: Candidate;
  selection?: CandidateSelectionControls;
}) {
  const t = messages.scan;
  const blocked = candidate.cleanup.blocked;
  const counts = candidate.eligibility === "eligible" || candidate.eligibility === "needsReview";
  const details: [string, string][] = [
    [t.candidate.logical, bytes(candidate.logicalBytes)],
    [t.candidate.allocated, bytes(candidate.allocatedBytes)],
    [t.candidate.reclaimable, counts ? bytes(candidate.reclaimableBytes) : t.candidate.excluded],
    [
      t.candidate.modified,
      candidate.lastModified === null ? t.candidate.unknown : formatDate(candidate.lastModified),
    ],
  ];
  const age = candidate.ageDays === null ? t.ageUnknown : t.age(candidate.ageDays);

  return (
    <li className="flex min-w-0 gap-3 border-b border-ridge/60 py-2 last:border-b-0">
      {selection ? <SelectBox candidate={candidate} selection={selection} /> : null}
      <div className="min-w-0 grow">
        <div className="flex flex-wrap items-start justify-between gap-x-4 gap-y-1">
          <div className="min-w-0">
            <p className="truncate font-mono text-sm text-snow">{candidate.name}</p>
            <p className="truncate text-xs text-mist" title={candidate.displayPath}>
              {candidate.displayPath}
            </p>
          </div>
          <div className="flex shrink-0 flex-wrap gap-1.5">
            <Badge tone={riskTone[candidate.risk]}>{t.risk[candidate.risk]}</Badge>
            <Badge tone={eligibilityTone[candidate.eligibility]}>
              {t.eligibility[candidate.eligibility]}
            </Badge>
          </div>
        </div>
        <p className="mt-0.5 text-xs text-frost">
          {t.reason[candidate.reason]} · {age}
        </p>
        {candidate.eligibilityReason ? (
          <p
            className={
              candidate.eligibility === "protected"
                ? "mt-0.5 text-xs text-ember"
                : "mt-0.5 text-xs text-amber"
            }
          >
            {t.eligibilityReason[candidate.eligibilityReason]}
          </p>
        ) : null}
        <dl className="mt-1 flex flex-wrap gap-x-5 gap-y-0.5 text-xs">
          {details.map(([label, value]) => (
            <div key={label} className="flex gap-1.5">
              <dt className="text-mist">{label}</dt>
              <dd className="font-mono text-frost tabular-nums">{value}</dd>
            </div>
          ))}
        </dl>
        {selection && blocked ? (
          <p className="mt-0.5 text-xs text-mist">
            {messages.cleanupPage.selection.blocked(messages.cleanupPage.blocked[blocked])}
          </p>
        ) : null}
      </div>
    </li>
  );
}

interface PagerProps {
  label: string;
  offset: number;
  total: number;
  busy: boolean;
  onMove: (offset: number) => void;
}

function Pager({ label, offset, total, busy, onMove }: PagerProps) {
  const t = messages.scan.list;
  return (
    <nav aria-label={label} className="flex items-center justify-end gap-2">
      <Button
        size="sm"
        disabled={offset === 0 || busy}
        onClick={() => onMove(Math.max(0, offset - CANDIDATE_PAGE_SIZE))}
      >
        {t.previous}
      </Button>
      <Button
        size="sm"
        disabled={offset + CANDIDATE_PAGE_SIZE >= total || busy}
        onClick={() => onMove(offset + CANDIDATE_PAGE_SIZE)}
      >
        {t.next}
      </Button>
    </nav>
  );
}

/**
 * Paginated, read-only list of one category's entries. Search, eligibility
 * filter and order are applied by the backend to the whole category; only one
 * page is ever in memory here.
 */
export function CandidateList({ sessionId, category, report, selection }: CandidateListProps) {
  const t = messages.scan.list;
  const titleId = useId();
  const searchId = useId();
  const filterId = useId();
  const sortId = useId();
  const [searchInput, setSearchInput] = useState("");
  const [query, setQuery] = useState<CandidateQuery>(DEFAULT_QUERY);
  const [offset, setOffset] = useState(0);
  const [attempt, setAttempt] = useState(0);
  const [load, setLoad] = useState<Load>({ request: "", page: null, failed: false });
  // Session and category are part of the key so an answer can never be shown
  // as the current one for another session, even without a remount.
  const request = JSON.stringify([sessionId, category, query, offset, attempt]);

  // Debounced search: the backend sees the text once typing pauses.
  useEffect(() => {
    if (searchInput === query.search) return;
    const timer = window.setTimeout(() => {
      setQuery((current) => ({ ...current, search: searchInput }));
      setOffset(0);
    }, SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [searchInput, query.search]);

  useEffect(() => {
    let active = true;
    fetchScanCandidates(sessionId, category, query, offset, CANDIDATE_PAGE_SIZE)
      .then((page) => {
        if (active) setLoad({ request, page, failed: false });
      })
      .catch(() => {
        if (active) setLoad((current) => ({ request, page: current.page, failed: true }));
      });
    return () => {
      active = false;
    };
  }, [sessionId, category, query, offset, request]);

  // Loading until the answer to the current request arrives; the previous
  // page stays visible meanwhile.
  const status = load.request !== request ? "loading" : load.failed ? "error" : "ready";
  const busy = status === "loading";
  const retry = useCallback(() => setAttempt((value) => value + 1), []);
  const page = load.page;
  const total = page?.total ?? 0;
  const label = messages.scan.categories[category].label;
  const filtered = query.search.trim() !== "" || query.eligibility !== null;

  const update = (change: Partial<CandidateQuery>) => {
    setQuery((current) => ({ ...current, ...change }));
    setOffset(0);
  };
  const clear = () => {
    setSearchInput("");
    update({ search: "", eligibility: null });
  };
  const countOf = (eligibility: Eligibility) => (report ? report[eligibility] : null);
  const pager = (position: "top" | "bottom") =>
    total > CANDIDATE_PAGE_SIZE ? (
      <Pager
        label={position === "top" ? t.paginationTop : t.paginationBottom}
        offset={offset}
        total={total}
        busy={busy}
        onMove={setOffset}
      />
    ) : null;

  return (
    <section aria-labelledby={titleId} className="min-w-0 rounded-lg border border-ridge bg-slate">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-ridge/60 px-6 py-3">
        <h2 id={titleId} className="truncate text-base font-semibold text-snow">
          {t.title(label)}
        </h2>
        <div className="flex flex-wrap items-center gap-3">
          {page && total > 0 ? (
            <span className="font-mono text-sm text-mist tabular-nums">
              {t.range(page.offset + 1, page.offset + page.items.length, total)}
            </span>
          ) : null}
          {pager("top")}
        </div>
      </div>

      <div
        role="group"
        aria-label={t.controls}
        className="flex flex-wrap items-center gap-2 border-b border-ridge/60 px-6 py-2.5"
      >
        <label htmlFor={searchId} className="sr-only">
          {t.search}
        </label>
        <input
          id={searchId}
          type="search"
          value={searchInput}
          maxLength={MAX_SEARCH_LENGTH}
          placeholder={t.searchPlaceholder}
          onChange={(event) => setSearchInput(event.target.value)}
          className={`${FIELD} grow basis-56`}
        />
        <label htmlFor={filterId} className="sr-only">
          {t.filter}
        </label>
        <select
          id={filterId}
          value={query.eligibility ?? ""}
          onChange={(event) =>
            update({
              eligibility: event.target.value === "" ? null : (event.target.value as Eligibility),
            })
          }
          className={FIELD}
        >
          <option value="">{t.filterAll}</option>
          {ELIGIBILITIES.map((eligibility) => {
            const name = messages.scan.eligibility[eligibility];
            const count = countOf(eligibility);
            return (
              <option key={eligibility} value={eligibility}>
                {count === null ? name : t.filterOption(name, formatCount(count))}
              </option>
            );
          })}
        </select>
        <label htmlFor={sortId} className="sr-only">
          {t.sort}
        </label>
        <select
          id={sortId}
          value={`${query.sort}-${query.order}`}
          onChange={(event) => {
            const [sort, order] = event.target.value.split("-") as [CandidateSort, SortOrder];
            update({ sort, order });
          }}
          className={FIELD}
        >
          {SORT_OPTIONS.map((option) => (
            <option key={option} value={option}>
              {t.sortOptions[option]}
            </option>
          ))}
        </select>
      </div>

      <div className="px-6 py-1" aria-busy={busy}>
        {status === "error" ? (
          <div className="flex flex-wrap items-center gap-3 py-3">
            <p role="alert" className="text-sm text-ember">
              {t.error}
            </p>
            <Button size="sm" onClick={retry}>
              {t.retry}
            </Button>
          </div>
        ) : null}
        {busy && !page ? <p className="py-3 text-sm text-mist">{t.loading}</p> : null}
        {page && page.items.length === 0 && status === "ready" ? (
          filtered ? (
            <div className="flex flex-wrap items-center gap-3 py-3">
              <p className="text-sm text-mist">{t.noMatches}</p>
              <Button size="sm" onClick={clear}>
                {t.clearFilters}
              </Button>
            </div>
          ) : (
            <p className="py-3 text-sm text-mist">{t.empty}</p>
          )
        ) : null}
        {page && page.items.length > 0 ? (
          <ul>
            {page.items.map((candidate) => (
              <CandidateRow key={candidate.id} candidate={candidate} selection={selection} />
            ))}
          </ul>
        ) : null}
      </div>
      {total > CANDIDATE_PAGE_SIZE ? (
        <div className="border-t border-ridge/60 px-6 py-2.5">{pager("bottom")}</div>
      ) : null}
    </section>
  );
}
