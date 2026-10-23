/**
 * Terms a downloaded model comes with, shown under its row in setup and
 * Settings → Components. Plain text: Murmur has no general link opener.
 */
const MODEL_TERMS: Partial<Record<string, string>> = {
  "translator-model": "Provided under the Gemma Terms of Use: ai.google.dev/gemma/terms",
};

export const modelTerms = (componentId: string): string | undefined => MODEL_TERMS[componentId];
