import type { Language } from "../bindings/Language";
import { t } from "../lib/text";
import { useApp } from "../state/app";
import { Select } from "./fields";

/** Each in its own language, so that everyone can read theirs. */
const LANGUAGES: Record<Language, string> = { en: "English", ru: "Русский" };

/** `null` follows Windows. */
export function LanguageSelect({
  value,
  onChange,
}: {
  value: Language | null;
  onChange: (language: Language | null) => void;
}) {
  const system = useApp((a) => a.app.system_language);
  return (
    <Select<Language | "system">
      value={value ?? "system"}
      options={[
        { value: "system", label: t("Same as Windows ({language})", { language: LANGUAGES[system] }) },
        ...(Object.keys(LANGUAGES) as Language[]).map((id) => ({ value: id, label: LANGUAGES[id] })),
      ]}
      onChange={(id) => onChange(id === "system" ? null : id)}
    />
  );
}
