import { useEffect, useState } from "react";

/**
 * Tracks a CSS media query from React.
 *
 * Some labels have to change with the layout, not just with the CSS: the
 * bottom bar on a phone has room for "Tarefas", not for "Tarefas & Kanban".
 * A media query hook keeps the rendered text and the accessible name in
 * sync — two hidden copies of the same label would make the button announce
 * both.
 */
export function useMediaQuery(query: string): boolean {
  const [matches, setMatches] = useState(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return false;
    }
    return window.matchMedia(query).matches;
  });

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
      return;
    }
    const list = window.matchMedia(query);
    const onChange = (event: MediaQueryListEvent) => setMatches(event.matches);
    setMatches(list.matches);
    list.addEventListener?.("change", onChange);
    return () => list.removeEventListener?.("change", onChange);
  }, [query]);

  return matches;
}
