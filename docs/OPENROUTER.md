# OpenRouter free vision models on Android (`allia` branch)

The Android app on branch `allia` reads meter photos **only with AI** (no ML Kit / Tesseract OCR). You can use **Google Gemini**, **OpenRouter with free vision models**, or **Gemini with automatic fallback to OpenRouter free** when Gemini fails.

The desktop GUI on this branch still uses Gemini only.

## 1. Create an OpenRouter account and API key

1. Open **https://openrouter.ai/** and sign in / create an account.
2. Open **https://openrouter.ai/keys**.
3. Click **Create Key**, give it a name (for example `letocons`), and copy the key (`sk-or-v1-...`).
4. Keep the key private; it is stored only in the app's private settings on the phone and is not included in `.letocons.zip` bundles or backups.

OpenRouter documentation:

- Quickstart: **https://openrouter.ai/docs/quickstart**
- Free models collection: **https://openrouter.ai/collections/free-models**
- API keys: **https://openrouter.ai/keys**

## 2. Choose a free vision model

In letocons, **Settings → Análisis con IA · Gemini / OpenRouter** only accepts OpenRouter models whose id ends in **`:free`** (or `openrouter/free`). The app includes suggested free vision models:

- `google/gemma-4-31b-it:free`
- `google/gemma-4-26b-a4b-it:free`
- `nvidia/nemotron-3.5-super-vl:free`
- `nvidia/nemotron-3-nano-omni-30b-a3b-reasoning:free`
- `particle-ai/particle-1:free`

Free model names and availability change often. The model field is editable: copy a current free vision model id from **https://openrouter.ai/collections/free-models** (it must accept image input and end in `:free`).

## 3. Configure the Android app

1. Open **Settings → Análisis con IA · Gemini / OpenRouter**.
2. **Primary provider**:
   - **Gemini** — use `gemini-3.5-flash-lite` (or your Gemini model).
   - **OpenRouter (free)** — use a free vision model id ending in `:free`.
3. Paste the matching API key:
   - Gemini key: **https://aistudio.google.com/apikey**
   - OpenRouter key: **https://openrouter.ai/keys**
4. If Gemini is selected, leave **“Fallback: if Gemini fails, use OpenRouter free”** enabled and paste an OpenRouter key to allow automatic fallback.
5. Tap **Guardar ajustes de IA**.
6. Open **Photos**, choose/take a photo and let it analyze. The result card shows the provider/model that answered, e.g. `OpenRouter gratis · google/gemma-4-31b-it:free` or `OpenRouter gratis (respaldo) · ...`.

## 4. How fallback works

- **Primary Gemini + fallback enabled**: the photo is sent to Gemini. If Gemini fails (quota `429`, model unavailable `404`, network error, invalid key, etc.) and an OpenRouter key is configured, the same JPEG is sent to the selected OpenRouter free model. If both fail, the error shows both reasons.
- **Primary Gemini, no Gemini key, fallback enabled with OpenRouter key**: OpenRouter free is used directly.
- **Primary OpenRouter**: all photos go to the selected OpenRouter free model; no Gemini fallback is used.
- The human confirmation step, duplicate-photo warnings, duplicate-reading warnings, skip, and bidirectional register handling are unchanged.

## 5. OpenRouter free tier limits (subject to change)

As of early 2027, OpenRouter free model variants (`:free`) are rate-limited to approximately:

- **20 requests per minute**
- **50 requests per day** for accounts that have purchased less than $10 of credits
- **1,000 requests per day** once the account has purchased at least $10 of credits

Failed requests may count toward limits. Free models can also be temporarily saturated by upstream providers.

Check current limits and terms:

- OpenRouter docs (limits/pricing): **https://openrouter.ai/docs**
- OpenRouter free models: **https://openrouter.ai/collections/free-models**

Review OpenRouter's privacy/terms before sending photos: free models may have different data-use policies, and photos are sent to the selected provider when the app analyzes them. If you need strictly local/offline reading, use a local vision model on a PC instead (not built into this Android branch).

## 6. Troubleshooting

| Error | Meaning / fix |
|---|---|
| `OpenRouter HTTP 401` | Invalid/missing OpenRouter API key — check **Ajustes → Análisis con IA** and https://openrouter.ai/keys |
| `OpenRouter HTTP 402` | Account balance issue / paid model — use a `:free` model or check OpenRouter credits |
| `OpenRouter HTTP 404` | Model id unavailable or retired — pick another current `:free` vision model from https://openrouter.ai/collections/free-models |
| `OpenRouter HTTP 429` | Free rate/daily limit reached — wait, use a different free model, add credits for higher daily cap, or configure Gemini |
| `Usa un modelo gratuito de OpenRouter...` | The model id does not end in `:free` — select a free model chip or copy a current `:free` vision id |
| `Gemini falló ... · OpenRouter también falló ...` | Both primary and fallback failed — read both provider messages (quota/model/key/network) |
| `Sin clave de IA` | No usable key for the selected route — configure Gemini and/or OpenRouter in Settings |

All AI responses on this branch are suggestions: the app applies them to editable fields, shows any duplicate/existing-reading warning, and never saves until you confirm.
