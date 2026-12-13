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
      <span aria-hidden="true">{watching ? "★" : "☆"}</span> {watching ? "Watching" : "Watch"}
    </button>
  );
}
