import { useCallback, useEffect, useRef, useState } from "react";
import { IconButton } from "../chromeIcons";
import { t } from "../i18n";

interface Props {
  activeTab: string | null;
  /** Changes when tabs or groups change, so overflow is measured again. */
  layoutKey: string;
  listOpen: boolean;
  onList: (anchor: HTMLElement) => void;
  children: React.ReactNode;
}

/** Single-line scrolling tab strip; arrows and the tab list appear only on overflow. */
export default function TabBar({ activeTab, layoutKey, listOpen, onList, children }: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [edges, setEdges] = useState({ overflow: false, left: false, right: false });

  const measure = useCallback(() => {
    const el = scroller.current;
    if (!el) return;
    const max = el.scrollWidth - el.clientWidth;
    const next = { overflow: max > 1, left: el.scrollLeft > 1, right: el.scrollLeft < max - 1 };
    setEdges((prev) => (prev.overflow === next.overflow && prev.left === next.left && prev.right === next.right ? prev : next));
  }, []);

  // Keeps the active tab whole when the strip shrinks, not only when it changes.
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const reveal = (behavior: ScrollBehavior) => {
      measure();
      el.querySelector(`[data-tab-key="${activeTab}"]`)?.scrollIntoView({ block: "nearest", inline: "nearest", behavior });
    };
    reveal("smooth");
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      reveal("auto");
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [activeTab, layoutKey, measure]);

  const page = (dir: 1 | -1) => {
    const el = scroller.current;
    el?.scrollBy({ left: dir * Math.max(160, el.clientWidth * 0.6), behavior: "smooth" });
  };

  return (
    <>
      <div
        ref={scroller}
        role="tablist"
        aria-label={t("tabs.open_tabs")}
        className="no-scrollbar flex h-full min-w-0 flex-1 flex-nowrap items-center gap-1.5 overflow-x-auto overflow-y-hidden"
        onScroll={measure}
        onWheel={(e) => {
          if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) e.currentTarget.scrollLeft += e.deltaY;
        }}
      >
        {children}
      </div>
      {edges.overflow && (
        <div className="flex shrink-0 items-center">
          <IconButton icon="left" label={t("tabs.scroll_left")} disabled={!edges.left} onClick={() => page(-1)} />
          <IconButton icon="right" label={t("tabs.scroll_right")} disabled={!edges.right} onClick={() => page(1)} />
          <IconButton icon="down" label={t("tabs.list")} open={listOpen} onClick={(e) => onList(e.currentTarget)} />
        </div>
      )}
    </>
  );
}
