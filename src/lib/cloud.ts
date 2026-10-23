import type { CloudProvider, Settings } from "./api";

export interface ProviderInfo {
  id: CloudProvider;
  /** What people call it. */
  name: string;
  company: string;
  keyPlaceholder: string;
  /** Where to make a key. */
  keysUrl: string;
  /** The settings field that holds this provider's model. */
  modelField: "polishModel" | "openaiModel" | "geminiModel";
  /** Shown before the provider's own list loads, and if it can't. */
  suggested: [id: string, label: string][];
}

export const PROVIDERS: ProviderInfo[] = [
  {
    id: "claude",
    name: "Claude",
    company: "Anthropic",
    keyPlaceholder: "sk-ant-…",
    keysUrl: "console.anthropic.com",
    modelField: "polishModel",
    suggested: [
      ["claude-opus-5-5", "Claude Opus 5.5 — best quality"],
      ["claude-sonnet-5-5", "Claude Sonnet 5.5 — balanced"],
      ["claude-haiku-5-5", "Claude Haiku 5.5 — fastest"],
    ],
  },
  {
    id: "openai",
    name: "ChatGPT",
    company: "OpenAI",
    keyPlaceholder: "sk-…",
    keysUrl: "platform.openai.com/api-keys",
    modelField: "openaiModel",
    suggested: [["gpt-5.5", "GPT-5.5"]],
  },
  {
    id: "gemini",
    name: "Gemini",
    company: "Google",
    keyPlaceholder: "AIza…",
    keysUrl: "aistudio.google.com/apikey",
    modelField: "geminiModel",
    suggested: [["gemini-3.8-flash", "Gemini 3.8 Flash — fast"]],
  },
];

export const providerInfo = (id: CloudProvider) => PROVIDERS.find((p) => p.id === id) ?? PROVIDERS[0];

/** "Claude", "ChatGPT" or "Gemini": the cloud model in use. */
export const cloudName = (settings: Settings) => providerInfo(settings.cloudProvider).name;
