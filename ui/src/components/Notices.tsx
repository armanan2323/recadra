import { CircleAlert, CircleCheck, Info, TriangleAlert, X } from "lucide-react";
import { useEffect, useState } from "react";
import type { NoticeLevel } from "../bindings/NoticeLevel";
import { said, t } from "../lib/text";
import { noticeActionLabel, runNoticeAction } from "../state/actions";
import { type ShownNotice, dismissNotice, useNotices } from "../state/notices";
import { Button, IconButton } from "./Button";

const ICONS = { info: Info, success: CircleCheck, warning: TriangleAlert, error: CircleAlert };

/** Good news disappears. Problems stay until the user has seen them. */
const SHOWN_MS: Record<NoticeLevel, number | null> = {
  info: 7000,
  success: 7000,
  warning: 20_000,
  error: null,
};

function NoticeBox({ notice }: { notice: ShownNotice }) {
  const { id, level, message, detail, action } = notice;
  const [held, setHeld] = useState(false);
  const [open, setOpen] = useState(false);
  useEffect(() => {
    const time = SHOWN_MS[level];
    if (time === null || held || open) return;
    const timer = setTimeout(() => dismissNotice(id), time);
    return () => clearTimeout(timer);
  }, [id, level, held, open]);
  const Icon = ICONS[level];
  return (
    <div
      role={level === "error" || level === "warning" ? "alert" : "status"}
      className={`notice notice-${level}`}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={() => setHeld(false)}
    >
      <Icon size={16} aria-hidden className="notice-icon" />
      <div className="notice-text">
        <p>{said(message)}</p>
        {open && detail && <p className="notice-detail">{said(detail)}</p>}
        {(action ?? detail) && (
          <div className="notice-actions">
            {action && (
              <Button
                onClick={() => {
                  void runNoticeAction(action);
                  dismissNotice(id);
                }}
              >
                {noticeActionLabel(action)}
              </Button>
            )}
            {detail && (
              <Button kind="quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
                {open ? t("Hide details") : t("Details")}
              </Button>
            )}
          </div>
        )}
      </div>
      <IconButton icon={X} label={t("Dismiss")} size={14} onClick={() => dismissNotice(id)} />
    </div>
  );
}

export function Notices() {
  const list = useNotices((s) => s.list);
  return (
    <section className="notices" aria-label={t("Messages")}>
      {list.map((notice) => (
        <NoticeBox key={notice.id} notice={notice} />
      ))}
    </section>
  );
}
