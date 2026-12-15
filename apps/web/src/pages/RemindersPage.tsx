import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AlarmClock,
  BellOff,
  BellRing,
  CalendarClock,
  CheckCheck,
  Clock,
  Coffee,
  Droplets,
  Pencil,
  Repeat,
  Sparkles,
  Trash2,
  Volume2,
  Zap,
} from "lucide-react";

import { Badge, Button, EmptyState, Input, PageHeader, Select } from "../components/ui";
import type { Alert, Reminder, ReminderSound, RepeatKind } from "../lib/ipc";

export interface CreateReminderOptions {
  body?: string;
  sound?: ReminderSound;
  repeatKind?: RepeatKind;
  fireAtIso?: string;
}

export interface RemindersPageProps {
  reminders: Reminder[];
  alerts: Alert[];
  newReminderTitle: string;
  dndUntil?: string | null;
  onChangeTitle: (v: string) => void;
  onCreateReminder: (delayMinutes: number, opts?: CreateReminderOptions) => void | Promise<void>;
  onToggleDnd?: () => void | Promise<void>;
  onResolveAlert: (id: string) => void | Promise<void>;
  onSnoozeAlert: (id: string) => void | Promise<void>;
  onExceptAlert: (id: string, note: string) => void | Promise<void>;
  onDismissAlert: (id: string) => void | Promise<void>;
  onSnoozeReminder: (id: string) => void | Promise<void>;
  onDismissReminder: (id: string) => void | Promise<void>;
  onDeleteReminder: (id: string) => void | Promise<void>;
  onUpdateReminder?: (
    id: string,
    patch: {
      title?: string;
      body?: string | null;
      fire_at?: string;
      repeat_kind?: RepeatKind;
      sound?: ReminderSound;
    }
  ) => void | Promise<void>;
}

function isWaterTitle(title: string): boolean {
  const lower = title.toLowerCase();
  return (
    lower.includes("água") ||
    lower.includes("agua") ||
    lower.includes("water") ||
    lower.includes("hidrata")
  );
}

function normalizeSoundKey(sound: string): "normal" | "urgent" | "none" {
  if (sound === "urgent") return "urgent";
  if (sound === "none") return "none";
  return "normal";
}

function formatShortTime(locale: string, iso?: string | null): string | null {
  if (!iso) return null;
  const parsed = Date.parse(iso);
  if (Number.isNaN(parsed)) return null;
  return new Date(parsed).toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" });
}

export function RemindersPage({
  reminders,
  alerts,
  newReminderTitle,
  dndUntil = null,
  onChangeTitle,
  onCreateReminder,
  onToggleDnd,
  onResolveAlert,
  onSnoozeAlert,
  onExceptAlert,
  onDismissAlert,
  onSnoozeReminder,
  onDismissReminder,
  onDeleteReminder,
  onUpdateReminder,
}: RemindersPageProps) {
  const { t, i18n } = useTranslation();
  const [exceptAlertId, setExceptAlertId] = useState<string | null>(null);
  const [exceptNote, setExceptNote] = useState("");
  const [body, setBody] = useState("");
  const [sound, setSound] = useState<ReminderSound>("normal");
  const [repeatKind, setRepeatKind] = useState<RepeatKind>("none");
  const [customDateTime, setCustomDateTime] = useState("");
  const [titleError, setTitleError] = useState<string | null>(null);
  const [scheduleError, setScheduleError] = useState<string | null>(null);
  const [bulkError, setBulkError] = useState<string | null>(null);
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [resolvingAll, setResolvingAll] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editTitle, setEditTitle] = useState("");
  const [editBody, setEditBody] = useState("");
  const [editFireAt, setEditFireAt] = useState("");
  const [editSound, setEditSound] = useState<ReminderSound>("normal");
  const [editRepeat, setEditRepeat] = useState<RepeatKind>("none");
  const [savingEdit, setSavingEdit] = useState(false);

  const openEditReminder = (rem: Reminder) => {
    setEditingId(rem.id);
    setEditTitle(rem.title);
    setEditBody(rem.body ?? "");
    const parsed = new Date(rem.fire_at);
    if (!Number.isNaN(parsed.getTime())) {
      const localIso = new Date(parsed.getTime() - parsed.getTimezoneOffset() * 60_000)
        .toISOString()
        .slice(0, 16);
      setEditFireAt(localIso);
    } else {
      setEditFireAt("");
    }
    setEditSound(normalizeSoundKey(rem.sound));
    setEditRepeat(rem.repeat_kind);
  };

  const handleSaveReminderEdit = async (e: React.FormEvent, id: string) => {
    e.preventDefault();
    if (!onUpdateReminder || !editTitle.trim() || savingEdit) return;
    setSavingEdit(true);
    try {
      let fireAtIso: string | undefined;
      if (editFireAt) {
        const parsed = new Date(editFireAt);
        if (!Number.isNaN(parsed.getTime())) {
          fireAtIso = parsed.toISOString();
        }
      }
      await onUpdateReminder(id, {
        title: editTitle.trim(),
        body: editBody.trim() || null,
        fire_at: fireAtIso,
        sound: editSound,
        repeat_kind: editRepeat,
      });
      setEditingId(null);
    } finally {
      setSavingEdit(false);
    }
  };

  useEffect(() => {
    if (!confirmDeleteId) return;
    const timer = window.setTimeout(() => setConfirmDeleteId(null), 4000);
    return () => window.clearTimeout(timer);
  }, [confirmDeleteId]);

  const dndActive = Boolean(dndUntil && Date.parse(dndUntil) > Date.now());

  const submitWithOptions = async (delayMinutes: number, fireAtIso?: string) => {
    const trimmedTitle = newReminderTitle.trim();
    if (!trimmedTitle) {
      // The error belongs to the field, not to a toast the user has to
      // connect back to the input.
      setTitleError(t("reminders.titleRequired"));
      return;
    }
    setTitleError(null);
    await onCreateReminder(delayMinutes, {
      body: body.trim() || undefined,
      sound,
      repeatKind,
      fireAtIso,
    });
    setBody("");
    if (fireAtIso) setCustomDateTime("");
  };

  const handleFormSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (customDateTime) {
      const parsed = new Date(customDateTime);
      if (Number.isNaN(parsed.getTime())) {
        // A broken date used to fall through to a one-minute reminder: the
        // user asked for a specific moment and got a different one, with a
        // success message.
        setScheduleError(t("reminders.invalidDateTime"));
        return;
      }
      setScheduleError(null);
      void submitWithOptions(1, parsed.toISOString());
      return;
    }
    void submitWithOptions(1);
  };

  const handleResolveAll = async () => {
    if (resolvingAll || alerts.length === 0) return;
    setResolvingAll(true);
    let failed = 0;
    try {
      for (const item of alerts) {
        try {
          await onResolveAlert(item.id);
        } catch {
          failed += 1;
        }
      }
    } finally {
      setResolvingAll(false);
    }
    if (failed > 0) {
      setBulkError(
        t("reminders.resolveAllPartial", {
          failed,
          total: alerts.length,
        })
      );
    } else {
      setBulkError(null);
    }
  };

  const templates: Array<{
    key: string;
    label: string;
    sound: ReminderSound;
    icon: typeof Droplets;
  }> = [
    { key: "water", label: t("reminders.tplWater"), sound: "normal", icon: Droplets },
    { key: "stretch", label: t("reminders.tplStretch"), sound: "normal", icon: Sparkles },
    { key: "break", label: t("reminders.tplBreak"), sound: "normal", icon: Coffee },
    { key: "meeting", label: t("reminders.tplMeeting"), sound: "urgent", icon: CalendarClock },
  ];

  return (
    <div className="space-y-6">
      <PageHeader
        icon={<BellRing className="aura-icon-lg" aria-hidden="true" />}
        title={t("reminders.title")}
        subtitle={t("reminders.subtitle")}
        badges={
          <>
            {alerts.length > 0 && (
              <Badge variant="warning" className="rounded-full px-2.5 py-0.5 text-aura-xs font-semibold">
                <BellRing className="aura-icon-xs" />
                {t("reminders.queueBadge", { count: alerts.length })}
              </Badge>
            )}
            {dndActive && dndUntil && (
              <Badge variant="warning" className="rounded-full px-2.5 py-0.5 text-aura-xs font-medium">
                <BellOff className="aura-icon-xs" aria-hidden="true" />
                {t("reminders.dndActiveUntil", {
                  time: new Date(dndUntil).toLocaleTimeString(i18n.language, {
                    hour: "2-digit",
                    minute: "2-digit",
                  }),
                })}
              </Badge>
            )}
          </>
        }
        actions={
          onToggleDnd ? (
            <Button
              size="sm"
              variant={dndActive ? "outline" : "secondary"}
              onClick={() => void onToggleDnd()}
              className={`rounded-aura-md text-xs font-semibold ${
                dndActive ? "bg-amber-500/20 text-amber-300 border-amber-500/40" : ""
              }`}
            >
              <BellOff className="aura-icon-sm" />
              {dndActive ? t("reminders.dndDisable") : t("reminders.dndEnable")}
            </Button>
          ) : undefined
        }
      />

      {/* Reminder Composer */}
      <div className="rounded-aura-lg aura-glass p-5 space-y-4">
        <form onSubmit={handleFormSubmit} className="space-y-3">
          <div className="flex flex-wrap items-center gap-2">
            <Input
              containerClassName="flex-1 min-w-[220px]"
              type="text"
              aria-label={t("reminders.titleLabel")}
              value={newReminderTitle}
              onChange={(e) => {
                setTitleError(null);
                onChangeTitle(e.target.value);
              }}
              placeholder={t("reminders.newPlaceholder")}
              error={titleError ?? undefined}
              className="px-3.5 text-sm"
            />
            <Button
              size="md"
              variant="primary"
              onClick={() => void submitWithOptions(1)}
              className="rounded-aura-md text-xs font-bold shadow-sm"
            >
              + {t("reminders.addIn1Min")}
            </Button>
            <Button
              size="md"
              variant="secondary"
              onClick={() => void submitWithOptions(5)}
              className="rounded-aura-md text-xs font-semibold"
            >
              + {t("reminders.addIn5Min")}
            </Button>
            <Button
              size="md"
              variant="secondary"
              onClick={() => void submitWithOptions(15)}
              className="rounded-aura-md text-xs font-semibold"
            >
              + {t("reminders.addIn15Min")}
            </Button>
            <Button
              size="md"
              variant="secondary"
              onClick={() => void submitWithOptions(60)}
              className="rounded-aura-md text-xs font-semibold"
            >
              + {t("reminders.addIn1Hour")}
            </Button>
            <Button
              size="md"
              variant="outline"
              onClick={() => void submitWithOptions(0)}
              className="rounded-aura-md border-amber-500/40 text-amber-300 hover:bg-amber-500/15 text-xs font-semibold"
            >
              <Zap className="aura-icon-sm" aria-hidden="true" />
              {t("reminders.addNow")}
            </Button>
          </div>

          <div className="flex flex-wrap items-center gap-2.5 text-xs">
            <Input
              containerClassName="flex-1 min-w-[200px]"
              type="text"
              aria-label={t("reminders.bodyLabel")}
              value={body}
              onChange={(e) => setBody(e.target.value)}
              placeholder={t("reminders.bodyPlaceholder")}
              className="text-xs"
            />
            <label className="inline-flex items-center gap-1.5 text-aura-text-muted">
              <span>{t("reminders.soundLabel")}</span>
              <Select
                containerClassName="w-auto"
                value={sound}
                onChange={(e) => setSound(e.target.value as ReminderSound)}
                className="rounded-aura-md text-xs"
              >
                <option value="normal">{t("reminders.sounds.normal")}</option>
                <option value="urgent">{t("reminders.sounds.urgent")}</option>
                <option value="none">{t("reminders.sounds.none")}</option>
              </Select>
            </label>
            <label className="inline-flex items-center gap-1.5 text-aura-text-muted">
              <span>{t("reminders.repeatLabel")}</span>
              <Select
                containerClassName="w-auto"
                value={repeatKind}
                onChange={(e) => setRepeatKind(e.target.value as RepeatKind)}
                className="rounded-aura-md text-xs"
              >
                <option value="none">{t("reminders.repeats.none")}</option>
                <option value="daily">{t("reminders.repeats.daily")}</option>
                <option value="weekly">{t("reminders.repeats.weekly")}</option>
                <option value="monthly">{t("reminders.repeats.monthly")}</option>
              </Select>
            </label>
            <div className="inline-flex items-center gap-1.5 text-aura-text-muted">
              <span>{t("reminders.customDateTime")}</span>
              <Input
                containerClassName="w-auto"
                type="datetime-local"
                aria-label={t("reminders.customDateTime")}
                value={customDateTime}
                onChange={(e) => {
                  setScheduleError(null);
                  setCustomDateTime(e.target.value);
                }}
                error={scheduleError ?? undefined}
                className="rounded-aura-md px-2.5 text-xs"
              />
            </div>
            {customDateTime && (
              <Button
                size="md"
                variant="outline"
                onClick={() => {
                  const parsed = new Date(customDateTime);
                  if (Number.isNaN(parsed.getTime())) {
                    setScheduleError(t("reminders.invalidDateTime"));
                    return;
                  }
                  setScheduleError(null);
                  void submitWithOptions(1, parsed.toISOString());
                }}
                className="rounded-aura-md bg-sky-500/20 text-xs font-semibold text-sky-300 border-sky-500/40 hover:bg-sky-500/30"
              >
                <CalendarClock className="aura-icon-sm" aria-hidden="true" />
                {t("reminders.scheduleCustom")}
              </Button>
            )}
          </div>
        </form>

        {/* Quick Template Pills */}
        <div className="flex flex-wrap items-center gap-2 pt-2 border-t border-aura-border/35">
          <span className="text-aura-xs font-medium text-aura-text-muted">
            {t("reminders.quickTemplates")}
          </span>
          {templates.map((tpl) => {
            const Icon = tpl.icon;
            return (
              <Button
                key={tpl.key}
                size="sm"
                variant="ghost"
                onClick={() => {
                  onChangeTitle(tpl.label);
                  setSound(tpl.sound);
                }}
                className="min-h-7 h-7 rounded-full aura-glass-pill px-2.5 text-aura-xs font-medium text-aura-secondary hover:text-aura-accent"
              >
                <Icon className="aura-icon-xs text-aura-accent" aria-hidden="true" />
                {tpl.label}
              </Button>
            );
          })}
        </div>
      </div>

      {/* Pending Alerts */}
      <div className="rounded-aura-lg aura-glass p-5 space-y-3">
        <section className="flex flex-wrap items-center justify-between gap-2">
          <section className="flex items-center gap-2">
            <BellRing className="aura-icon-md text-amber-400" />
            <h3 className="text-sm font-semibold text-amber-300">{t("reminders.activeAlerts")}</h3>
            <Badge variant="warning" className="rounded-full px-2 py-0.5 text-aura-xs font-semibold">
              {alerts.length}
            </Badge>
          </section>
          {alerts.length > 1 && (
            <Button
              size="sm"
              variant="outline"
              disabled={resolvingAll}
              loading={resolvingAll}
              onClick={() => void handleResolveAll()}
              className="rounded-aura-md bg-emerald-500/20 text-xs font-semibold text-emerald-300 border-emerald-500/40 hover:bg-emerald-500/30"
            >
              <CheckCheck className="aura-icon-sm" />
              {t("reminders.resolveAll")}
            </Button>
          )}
        </section>
        {bulkError && (
          <p role="alert" className="text-xs text-aura-danger">
            {bulkError}
          </p>
        )}
        {alerts.length === 0 ? (
          <EmptyState
            icon={<BellRing className="aura-icon-lg" />}
            title={t("reminders.noAlerts")}
            className="py-6"
          />
        ) : (
          <div className="space-y-2.5">
            {alerts.map((a) => {
              const water = a.kind === "routine" && isWaterTitle(a.title);
              const isUrgent = a.severity === "urgent";
              const createdTime = formatShortTime(i18n.language, a.created_at);
              return (
                <div
                  key={a.id}
                  className={`rounded-aura-lg aura-glass-elevated p-4 ring-1 space-y-2.5 ${
                    isUrgent ? "ring-rose-500/45" : "ring-amber-500/35"
                  }`}
                >
                  <div className="flex flex-wrap items-start justify-between gap-3">
                    <div className="flex items-start gap-3 min-w-0 flex-1">
                      <div
                        className={`rounded-aura-md p-2.5 ring-1 shrink-0 ${
                          water
                            ? "bg-sky-500/15 ring-sky-400/35"
                            : isUrgent
                              ? "bg-rose-500/15 ring-rose-400/35"
                              : "bg-amber-500/15 ring-amber-400/35"
                        }`}
                      >
                        {water ? (
                          <Droplets className="aura-icon-md text-sky-400" />
                        ) : (
                          <BellRing
                            className={`aura-icon-md animate-pulse ${
                              isUrgent ? "text-rose-400" : "text-amber-400"
                            }`}
                          />
                        )}
                      </div>
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="text-sm font-semibold text-slate-100 break-words">
                            {a.title}
                          </span>
                          <Badge variant="neutral" className="rounded-full px-2 py-0.5 text-aura-2xs font-semibold">
                            {a.kind === "routine"
                              ? t("reminders.kindRoutine")
                              : t("reminders.kindReminder")}
                          </Badge>
                          <Badge
                            variant={isUrgent ? "danger" : "warning"}
                            className="rounded-full px-2 py-0.5 text-aura-2xs font-semibold"
                          >
                            {isUrgent
                              ? t("reminders.severityUrgent")
                              : t("reminders.severityNormal")}
                          </Badge>
                          {createdTime && (
                            <span className="inline-flex items-center gap-1 text-aura-xs text-slate-400">
                              <Clock className="aura-icon-xs" />
                              {createdTime}
                            </span>
                          )}
                        </div>
                        {a.body && <div className="text-xs text-slate-300 break-words">{a.body}</div>}
                      </div>
                    </div>
                    <div className="flex flex-wrap gap-2 shrink-0">
                      <Button
                        size="sm"
                        variant="primary"
                        onClick={() => void onResolveAlert(a.id)}
                        className="rounded-aura-md bg-aura-success text-xs font-bold text-aura-inverse hover:bg-aura-success/90"
                      >
                        ✓ {t("reminders.resolve")}
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void onSnoozeAlert(a.id)}
                        className="rounded-aura-md text-xs font-medium"
                      >
                        <AlarmClock className="aura-icon-xs text-sky-400" />
                        {t("reminders.snooze")}
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => {
                          // Switching to another alert must not carry the note
                          // typed for the previous one.
                          if (exceptAlertId === a.id) {
                            setExceptAlertId(null);
                          } else {
                            setExceptAlertId(a.id);
                            setExceptNote("");
                          }
                        }}
                        className="rounded-aura-md text-xs font-medium text-amber-300"
                      >
                        {t("reminders.except")}
                      </Button>
                      <Button
                        size="sm"
                        variant="ghost"
                        onClick={() => void onDismissAlert(a.id)}
                        className="rounded-aura-md text-xs font-medium"
                      >
                        {t("reminders.dismiss")}
                      </Button>
                    </div>
                  </div>
                  {exceptAlertId === a.id && (
                    <form
                      onSubmit={async (e) => {
                        e.preventDefault();
                        if (!exceptNote.trim()) return;
                        await onExceptAlert(a.id, exceptNote.trim());
                        setExceptAlertId(null);
                        setExceptNote("");
                      }}
                      className="flex gap-2 pt-2 border-t border-slate-800/70"
                    >
                      <Input
                        containerClassName="flex-1"
                        type="text"
                        aria-label={t("reminders.exceptNoteLabel")}
                        value={exceptNote}
                        onChange={(e) => setExceptNote(e.target.value)}
                        placeholder={t("reminders.exceptPlaceholder")}
                        className="py-1.5 text-xs"
                      />
                      <Button
                        type="submit"
                        size="sm"
                        variant="primary"
                        className="rounded-aura-md bg-aura-warning text-xs font-semibold text-aura-inverse hover:bg-aura-warning/90"
                      >
                        {t("kanban.save")}
                      </Button>
                    </form>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Reminders List */}
      <div className="rounded-aura-lg aura-glass p-5 space-y-3">
        <section className="flex items-center gap-2">
          <CalendarClock className="aura-icon-md text-sky-400" />
          <h3 className="text-sm font-semibold text-slate-200">{t("reminders.upcoming")}</h3>
          <Badge variant="neutral" className="rounded-full px-2 py-0.5 text-aura-xs font-semibold">
            {reminders.length}
          </Badge>
        </section>
        {reminders.length === 0 ? (
          <EmptyState
            icon={<AlarmClock className="aura-icon-lg" />}
            title={t("reminders.noReminders")}
            className="py-6"
          />
        ) : (
          <div className="space-y-2">
            {reminders.map((r) => {
              const statusLabel =
                r.status === "snoozed"
                  ? t("reminders.statusSnoozed")
                  : t("reminders.statusPending");
              const soundKey = normalizeSoundKey(r.sound);
              return (
                <div
                  key={r.id}
                  className="rounded-aura-md aura-glass-pill p-3.5 space-y-3"
                >
                  {editingId === r.id ? (
                    <form
                      onSubmit={(e) => void handleSaveReminderEdit(e, r.id)}
                      className="space-y-2.5"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <Input
                          containerClassName="flex-1 min-w-[200px]"
                          aria-label={t("reminders.titleLabel")}
                          value={editTitle}
                          onChange={(e) => setEditTitle(e.target.value)}
                          placeholder={t("reminders.newPlaceholder")}
                          className="text-sm"
                          required
                        />
                        <Input
                          containerClassName="flex-1 min-w-[180px]"
                          aria-label={t("reminders.bodyLabel")}
                          value={editBody}
                          onChange={(e) => setEditBody(e.target.value)}
                          placeholder={t("reminders.bodyPlaceholder")}
                          className="text-xs"
                        />
                      </div>
                      <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
                        <div className="flex flex-wrap items-center gap-2">
                          <Input
                            containerClassName="w-auto"
                            type="datetime-local"
                            aria-label={t("reminders.customDateTime")}
                            value={editFireAt}
                            onChange={(e) => setEditFireAt(e.target.value)}
                            className="rounded-aura-md px-2.5 text-xs"
                          />
                          <Select
                            containerClassName="w-auto"
                            aria-label={t("reminders.soundLabel")}
                            value={editSound}
                            onChange={(e) => setEditSound(e.target.value as ReminderSound)}
                            className="rounded-aura-md text-xs"
                          >
                            <option value="normal">{t("reminders.sounds.normal")}</option>
                            <option value="urgent">{t("reminders.sounds.urgent")}</option>
                            <option value="none">{t("reminders.sounds.none")}</option>
                          </Select>
                          <Select
                            containerClassName="w-auto"
                            aria-label={t("reminders.repeatLabel")}
                            value={editRepeat}
                            onChange={(e) => setEditRepeat(e.target.value as RepeatKind)}
                            className="rounded-aura-md text-xs"
                          >
                            <option value="none">{t("reminders.repeats.none")}</option>
                            <option value="daily">{t("reminders.repeats.daily")}</option>
                            <option value="weekly">{t("reminders.repeats.weekly")}</option>
                            <option value="monthly">{t("reminders.repeats.monthly")}</option>
                          </Select>
                        </div>
                        <div className="flex items-center gap-2">
                          <Button
                            type="button"
                            size="sm"
                            variant="ghost"
                            onClick={() => setEditingId(null)}
                          >
                            {t("kanban.cancel")}
                          </Button>
                          <Button
                            type="submit"
                            size="sm"
                            variant="primary"
                            loading={savingEdit}
                            disabled={savingEdit || !editTitle.trim()}
                          >
                            {t("kanban.save")}
                          </Button>
                        </div>
                      </div>
                    </form>
                  ) : (
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div className="min-w-0 flex-1 space-y-1">
                        <div className="flex flex-wrap items-center gap-2">
                          <span className="text-sm font-semibold text-aura-primary break-words">
                            {r.title}
                          </span>
                          <Badge
                            variant={r.status === "snoozed" ? "warning" : "info"}
                            className="rounded-full px-2 py-0.5 text-aura-2xs font-semibold"
                          >
                            {statusLabel}
                          </Badge>
                        </div>
                        {r.body && <div className="text-xs text-aura-text-muted truncate">{r.body}</div>}
                        <div className="flex flex-wrap items-center gap-2.5 text-aura-xs text-aura-text-muted">
                          <span className="inline-flex items-center gap-1 tabular-nums">
                            <Clock className="aura-icon-xs" aria-hidden="true" />
                            {new Date(r.fire_at).toLocaleString(i18n.language)}
                          </span>
                          <span className="inline-flex items-center gap-1">
                            <Volume2 className="aura-icon-xs" aria-hidden="true" />
                            {t(`reminders.sounds.${soundKey}`)}
                          </span>
                          {r.repeat_kind !== "none" && (
                            <span className="inline-flex items-center gap-1 text-aura-accent">
                              <Repeat className="aura-icon-xs" aria-hidden="true" />
                              {t(`reminders.repeats.${r.repeat_kind}`)}
                            </span>
                          )}
                        </div>
                      </div>
                      <div className="flex flex-wrap items-center gap-2 shrink-0">
                        {onUpdateReminder && (
                          <Button
                            size="icon"
                            variant="secondary"
                            aria-label={t("reminders.edit")}
                            title={t("reminders.edit")}
                            onClick={() => openEditReminder(r)}
                            className="h-8 w-8 rounded-aura-md text-aura-secondary hover:text-aura-accent"
                          >
                            <Pencil className="aura-icon-sm" aria-hidden="true" />
                          </Button>
                        )}
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={() => void onSnoozeReminder(r.id)}
                          className="rounded-aura-md text-xs"
                        >
                          <AlarmClock className="aura-icon-xs text-sky-400" aria-hidden="true" />
                          {t("reminders.snooze")}
                        </Button>
                        <Button
                          size="sm"
                          variant="secondary"
                          onClick={() => void onDismissReminder(r.id)}
                          className="rounded-aura-md text-xs"
                        >
                          {t("reminders.dismiss")}
                        </Button>
                        {confirmDeleteId === r.id ? (
                          <Button
                            size="sm"
                            variant="danger"
                            onClick={() => {
                              setConfirmDeleteId(null);
                              void onDeleteReminder(r.id);
                            }}
                            className="rounded-aura-md text-xs font-semibold"
                          >
                            {t("reminders.confirmDelete")}
                          </Button>
                        ) : (
                          <Button
                            size="icon"
                            variant="secondary"
                            aria-label={t("kanban.delete")}
                            title={t("kanban.delete")}
                            onClick={() => setConfirmDeleteId(r.id)}
                            className="h-8 w-8 rounded-aura-md text-aura-text-muted hover:text-red-400"
                          >
                            <Trash2 className="aura-icon-sm" aria-hidden="true" />
                          </Button>
                        )}
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
