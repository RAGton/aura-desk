import React, { useEffect, useRef, useState } from "react";
import { Paperclip, Send, Square, X } from "lucide-react";
import { Button } from "../../../components/ui";

export interface ComposerAttachment {
  id: string;
  file: File;
  name: string;
  size: number;
  mimeType: string;
  previewUrl?: string;
}

const MAX_ATTACHMENT_BYTES = 10 * 1024 * 1024; // 10 MB

export interface AuraComposerProps {
  prompt: string;
  onChangePrompt: (value: string) => void;
  onKeyDown: (e: React.KeyboardEvent<HTMLTextAreaElement>) => void;
  onSubmit: (e: React.FormEvent) => void;
  sending: boolean;
  onStop?: () => void;
  placeholder: string;
  ariaLabel: string;
  inputRef?: React.RefObject<HTMLTextAreaElement>;
  transparencyClass?: string;
  highlighted?: boolean;
  attachments?: ComposerAttachment[];
  onAttachmentsChange?: (next: ComposerAttachment[]) => void;
  leftControls?: React.ReactNode;
  rightControls?: React.ReactNode;
  sendLabel?: string;
  stopLabel?: string;
  attachLabel?: string;
}

export const AuraComposer: React.FC<AuraComposerProps> = ({
  prompt,
  onChangePrompt,
  onKeyDown,
  onSubmit,
  sending,
  onStop,
  placeholder,
  ariaLabel,
  inputRef,
  transparencyClass = "bg-slate-900/75",
  highlighted = false,
  attachments: controlledAttachments,
  onAttachmentsChange,
  leftControls,
  rightControls,
  sendLabel = "Enviar",
  stopLabel = "Parar",
  attachLabel = "Anexar arquivo",
}) => {
  const [internalAttachments, setInternalAttachments] = useState<ComposerAttachment[]>([]);
  const [attachmentError, setAttachmentError] = useState<string | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const createdUrlsRef = useRef<Set<string>>(new Set());

  const attachments = controlledAttachments ?? internalAttachments;
  const setAttachments = (next: ComposerAttachment[]) => {
    if (onAttachmentsChange) {
      onAttachmentsChange(next);
    } else {
      setInternalAttachments(next);
    }
  };

  useEffect(() => {
    const urls = createdUrlsRef.current;
    return () => {
      urls.forEach((url) => URL.revokeObjectURL(url));
      urls.clear();
    };
  }, []);

  const addFiles = (files: FileList | File[] | null) => {
    if (!files || files.length === 0) return;
    setAttachmentError(null);

    const added: ComposerAttachment[] = [];
    for (const file of Array.from(files)) {
      if (file.size > MAX_ATTACHMENT_BYTES) {
        setAttachmentError(`Arquivo "${file.name}" excede o limite de 10 MB.`);
        continue;
      }
      const isImage = file.type.startsWith("image/");
      const isSupportedText =
        file.type.startsWith("text/") ||
        file.type === "application/json" ||
        file.type === "application/pdf" ||
        /\.(txt|md|json|csv|ts|tsx|js|jsx|py|rs|toml|yaml|yml|log)$/i.test(file.name);

      if (!isImage && !isSupportedText && file.type !== "") {
        setAttachmentError(`Tipo de arquivo não suportado: "${file.name}".`);
        continue;
      }

      let previewUrl: string | undefined;
      if (isImage && typeof URL.createObjectURL === "function") {
        previewUrl = URL.createObjectURL(file);
        createdUrlsRef.current.add(previewUrl);
      }

      added.push({
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        file,
        name: file.name || "anexo.png",
        size: file.size,
        mimeType: file.type || "application/octet-stream",
        previewUrl,
      });
    }

    if (added.length > 0) {
      setAttachments([...attachments, ...added]);
    }
  };

  const removeAttachment = (id: string) => {
    const target = attachments.find((a) => a.id === id);
    if (target?.previewUrl) {
      URL.revokeObjectURL(target.previewUrl);
      createdUrlsRef.current.delete(target.previewUrl);
    }
    setAttachments(attachments.filter((a) => a.id !== id));
  };

  const handlePaste = (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
    const items = e.clipboardData?.items;
    if (!items) return;
    const imageFiles: File[] = [];
    for (const item of Array.from(items)) {
      if (item.type.startsWith("image/")) {
        const f = item.getAsFile();
        if (f) imageFiles.push(f);
      }
    }
    if (imageFiles.length > 0) {
      addFiles(imageFiles);
    }
  };

  const canSend = (prompt.trim().length > 0 || attachments.length > 0) && !sending;

  return (
    <form
      onSubmit={onSubmit}
      onDragOver={(e) => {
        e.preventDefault();
        setIsDragging(true);
      }}
      onDragLeave={() => setIsDragging(false)}
      onDrop={(e) => {
        e.preventDefault();
        setIsDragging(false);
        addFiles(e.dataTransfer?.files ?? null);
      }}
      data-testid="aura-composer"
      className={`rounded-2xl border ${transparencyClass} p-2 space-y-2 transition-colors focus-within:border-sky-400/60 ${
        isDragging
          ? "border-sky-400 bg-sky-500/10"
          : highlighted
            ? "border-sky-400/70 shadow-[0_0_0_1px_rgba(56,189,248,0.2)]"
            : "border-sky-400/30"
      }`}
    >
      {attachments.length > 0 && (
        <div className="flex flex-wrap gap-2 px-1 pt-1" data-testid="aura-composer-attachments">
          {attachments.map((att) => (
            <div
              key={att.id}
              className="group relative flex items-center gap-1.5 rounded-xl border border-slate-700/80 bg-slate-900/80 px-2 py-1 text-[11px] text-slate-200"
            >
              {att.previewUrl ? (
                <img
                  src={att.previewUrl}
                  alt={att.name}
                  className="h-7 w-7 rounded object-cover"
                />
              ) : (
                <Paperclip className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
              )}
              <span className="max-w-[140px] truncate">{att.name}</span>
              <button
                type="button"
                onClick={() => removeAttachment(att.id)}
                aria-label={`Remover ${att.name}`}
                className="ml-0.5 rounded-full p-0.5 text-slate-400 hover:bg-slate-800 hover:text-rose-300"
              >
                <X className="h-3 w-3" aria-hidden="true" />
              </button>
            </div>
          ))}
        </div>
      )}

      {attachmentError && (
        <div role="alert" className="px-2 text-[11px] text-rose-300">
          {attachmentError}
        </div>
      )}

      <textarea
        ref={inputRef}
        rows={1}
        className="w-full resize-none border-0 bg-transparent px-2 py-1.5 text-sm leading-6 text-slate-100 placeholder:text-slate-400 focus:outline-none"
        value={prompt}
        onChange={(e) => onChangePrompt(e.target.value)}
        onKeyDown={onKeyDown}
        onPaste={handlePaste}
        placeholder={placeholder}
        aria-label={ariaLabel}
      />

      <div className="flex items-center justify-between gap-2 pt-1.5 border-t border-sky-400/15">
        <div className="flex min-w-0 flex-wrap items-center gap-1">
          <input
            ref={fileInputRef}
            type="file"
            multiple
            accept="image/*,text/*,.md,.json,.csv,.ts,.tsx,.js,.jsx,.py,.rs,.pdf"
            className="hidden"
            data-testid="aura-composer-file-input"
            onChange={(e) => {
              addFiles(e.target.files);
              e.target.value = "";
            }}
          />
          <Button
            type="button"
            size="sm"
            variant="ghost"
            aria-label={attachLabel}
            title={attachLabel}
            onClick={() => fileInputRef.current?.click()}
            className="rounded-lg h-7 w-7 p-0 text-slate-400 hover:text-sky-200 hover:bg-slate-800/70 shrink-0"
          >
            <Paperclip className="h-3.5 w-3.5" aria-hidden="true" />
          </Button>
          {leftControls}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {rightControls}
          {sending && onStop ? (
            <Button
              type="button"
              size="sm"
              variant="danger"
              onClick={onStop}
              aria-label={stopLabel}
              className="h-8 rounded-lg px-3 text-xs font-semibold"
            >
              <Square className="h-3 w-3 mr-1 fill-current" aria-hidden="true" />
              {stopLabel}
            </Button>
          ) : (
            <Button
              type="submit"
              size="sm"
              variant="primary"
              disabled={!canSend}
              aria-label={sendLabel}
              className="h-8 rounded-lg px-3 text-xs font-semibold"
            >
              <Send className="h-3.5 w-3.5 mr-1" aria-hidden="true" />
              {sendLabel}
            </Button>
          )}
        </div>
      </div>
    </form>
  );
};
