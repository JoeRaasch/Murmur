import { Search, X } from "lucide-react";
import { useMemo, type KeyboardEvent, type ReactNode, type Ref } from "react";

const escapeRegExp = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** `text` with every occurrence of the terms marked, ignoring case. */
export function Highlight({ text, terms }: { text: string; terms: string[] }) {
  const parts = useMemo(() => {
    const words = terms.filter(Boolean);
    if (!words.length) return [text];
    // Longest first, so "budget" wins over "bud" where both match.
    const pattern = new RegExp(`(${[...words].sort((a, b) => b.length - a.length).map(escapeRegExp).join("|")})`, "giu");
    return text.split(pattern);
  }, [text, terms]);
  if (parts.length === 1) return <>{text}</>;
  // With one capturing group, split puts the matches at the odd positions.
  return <>{parts.map((p, i): ReactNode => (i % 2 ? <mark key={i} className="hl">{p}</mark> : p))}</>;
}

/** A compact search box with a clear button. Esc clears it. */
export function SearchField({
  value,
  onChange,
  placeholder,
  label,
  inputRef,
  autoFocus,
  onKeyDown,
  children,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  label: string;
  inputRef?: Ref<HTMLInputElement>;
  autoFocus?: boolean;
  /** Runs before the built-in Esc handling; call preventDefault to skip it. */
  onKeyDown?: (e: KeyboardEvent<HTMLInputElement>) => void;
  /** Extra controls at the end, e.g. a match count. */
  children?: ReactNode;
}) {
  return (
    <div className="search-field">
      <Search size={14} className="search-field-icon" aria-hidden />
      <input
        ref={inputRef}
        className="search-field-input"
        value={value}
        placeholder={placeholder}
        aria-label={label}
        spellCheck={false}
        autoFocus={autoFocus}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          onKeyDown?.(e);
          if (e.defaultPrevented || e.nativeEvent.isComposing) return;
          if (e.key === "Escape" && value) {
            e.preventDefault();
            onChange("");
          }
        }}
      />
      {children}
      {value && (
        <button className="search-field-clear" aria-label="Clear search" title="Clear" onClick={() => onChange("")}>
          <X size={13} />
        </button>
      )}
    </div>
  );
}
