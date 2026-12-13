import { useWatchlist, type WatchItem } from "./watchlist";

/** Pins or unpins a company or investor in the local browser watchlist. */
export function WatchButton({ item }: { item: WatchItem }) {
  const { has, toggle } = useWatchlist();
  const watching = has(item);
  return (
    <button
      type="button"
      className={watching ? "watch-btn on" : "watch-btn"}
      aria-pressed={watching}
      onClick={() => toggle(item)}
      title={watching ? "Remove from your local watchlist" : "Pin to your local watchlist on this browser"}
    >
      <svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true" className="watch-icon">
        <path
          d="M3.5 2.5h9a.5.5 0 0 1 .5.5v11l-5-3.2L3 14V3a.5.5 0 0 1 .5-.5z"
          fill={watching ? "currentColor" : "none"}
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinejoin="round"
        />
      </svg>
      <span>{watching ? "Watching" : "Watch"}</span>
    </button>
  );
}
