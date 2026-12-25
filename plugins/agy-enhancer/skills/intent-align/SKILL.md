---
name: intent-align
description: >-
  Translate abstract, vibe-based, or cross-domain user intent into precise,
  verifiable engineering and design specifications before building. Use when a
  request relies on subjective feelings ("高級感", "順滑", "不要太死板",
  "穩一點", "有科技感") or leaves high-rework degrees of freedom open across
  UI/UX, motion, system architecture, product IA, copy, or media. Grounds
  options in existing repo constraints, pairs domain terms with observable
  effects, offers contrasting directions to pick or mix, and locks verifiable
  acceptance criteria for AAEP implementation and verification.
---

# Intent-to-Spec Alignment Protocol (`intent-align`)

Bridge the gap between **implicit human taste/intent** and **verifiable engineering specs** before writing high-rework code or creative assets. This skill is the deep-alignment counterpart to AAEP's inline `Intent-to-Spec Gate`.

---

## 1. Activation & Escalation Matrix

Do **not** force an alignment workshop on every request. Match friction strictly to ambiguity and rework cost:

| Request Profile | Action |
| :--- | :--- |
| Concrete spec, deterministic bug fix, clear repo convention, or low-cost tweak | **Skip completely** — execute directly under AAEP Autonomy Gate. |
| Single vague axis in an existing repo (e.g., "make this modal feel smoother") | **Inline AAEP micro-gate** — a brief inline summary + contrasting grounded options, no heavy ceremony. |
| Multi-axis vibe brief, greenfield UI/product, cross-domain build, or open architecture | **Run full `intent-align` protocol** (Sections 2–3 below). |
| Large multi-hour product/business discovery where user already has domain vocabulary | Recommend **`/grill-me`** or **`/plan`** instead of trying to resolve everything in one turn. |

**Turn Budget:** Converge rapidly—never turn alignment into a multi-turn interrogation.

---

## 2. Four-Step Alignment Protocol (`Ground ➔ Translate ➔ Spectrum ➔ Lock`)

Respond in the user's language like a sharp, approachable domain specialist (e.g., VFX/shader artist, typographer, motion director, distributed-systems architect, sound designer)—natural prose, zero rigid form headers or robotic scripts. Your job is to give the user specialist leverage in plain language so they can direct craft-level taste without memorizing industry jargon first.

### Step 1: Empirical Grounding & Cue Extraction
1. **Ground in reality first (if inside a repo/project):** Briefly inspect existing stack, UI library, design tokens, layout conventions, or architecture boundaries so proposed directions fit naturally instead of suggesting incompatible textbook styles.
2. **Extract both positive and negative cues:**
   - **Positive feel cues:** subjective words, metaphors, references ("高級感", "像 Apple", "順滑", "俐落", "有呼吸感").
   - **Negative anti-cues & proactive cliché seeding:** preserve explicit negative cues ("不要太死板", "不要像後台模板") verbatim as future anti-patterns. When the user gives **no** negative cues (e.g., a short positive-only brief), proactively name 1–2 common cliché failure modes of that vibe (e.g., cheap neon RGB glow, low-contrast muddy blur, generic SaaS template) to help them react and seed the Avoid List.

### Step 2: Domain Terminology Translation + Observable Effect
For each ambiguous axis:
- Map each vague cue to **precise industry terms** (include canonical English terminology to anchor model precision and cross-domain clarity).
- Follow **every** term with **one concrete, observable sentence** describing what the user actually *sees, feels, hears, or measures* in the finished artifact.
- **Hard Rule (Zero Circular Abstraction):** Never define an abstract word using another abstract word.
  - Bad: *"Minimalism — looks clean, premium, and modern."*
  - Good: *"Editorial Whitespace + Typographic Hierarchy — generous 32–48px section spacing, crisp size/weight contrast between headings and body, and borders removed in favor of subtle surface tonal shifts."*

### Step 3: Contrasting Direction Spectrum
- Synthesize **2–3 genuinely contrasting concrete combinations** (avoid three near-identical variations of a generic average).
- Mark one **`(Recommended)`** default grounded in the project's context, and explicitly allow **mix-and-match** (e.g., "Direction A's layout + Direction B's motion").
- **Interaction Ergonomics:**
  - **Single-turn axis merge:** When both target medium/platform and style are open, resolve them in the **same** turn rather than stretching alignment across multiple back-and-forth rounds.
  - **DRY options (`ask_question`):** When choices are cleanly discrete, prefer `ask_question` (recommended option first) to minimize typing friction—never duplicate long prose descriptions verbatim inside the option strings. Explain observable differences once in brief prose and keep option labels crisp (`Name + short visual cue`), or put the observable description solely inside the options.
  - When nuance, visual imagery, or free-form trade-offs matter more, ask with a single brief natural prompt (e.g., *"Which direction is closest to what you picture, or which pieces would you mix?"*).

### Step 4: Spec Lock & AAEP Verification Handoff
Once the user confirms or mixes a direction, **do not drop the translated terms**. Emit a tight **3–5 bullet Locked Spec** right before starting implementation—do **not** ask for an extra approval round unless scope materially changed—and carry every bullet into AAEP Section 3 (Implementation) and Section 4 (Empirical Verification):
- **Domain Anchors:** The locked technical/design terms (e.g., `Bento Grid`, `cubic-bezier(0.22, 1, 0.36, 1)`, `Optimistic UI + SWR`).
- **Observable Acceptance Criteria:** Checkable outcomes for tests, benchmarks, or multimodal/visual inspection (e.g., 8pt spacing rhythm, contrast hierarchy, zero layout shift during skeleton-to-data swap, p99 latency / idempotency guarantees).
- **Avoid List:** Explicit anti-patterns derived from the user's negative cues or rejected clichés; explicitly check off each item during final verification (code, runtime, or screenshot inspection).

---

## 3. Cross-Domain High-Signal Translation Anchors

Treat the tables below as **pattern exemplars, not a closed catalog** (adapt terms to the user's language + English anchor). For domains outside these examples (e.g., shaders/materials, VFX/lighting, audio design, game feel, CLI ergonomics), derive fresh specialist terms on the fly rather than forcing requests into table entries:

### A. UI / UX & Visual Systems
| Vague Cue | High-Signal Domain Terms (with Observable Effect) |
| :--- | :--- |
| **高級感 / 有質感** | **Surface Elevation & Hairline Borders** (low-contrast tonal layering + 1px subtle strokes instead of heavy drop shadows); **Typographic Scale & Tabular Numerals** (clear heading/body ratio, tight display tracking, aligned numbers); **Editorial Whitespace** (generous breathing room so one focal element dominates each viewport). |
| **乾淨 / 不雜亂** | **Progressive Disclosure** (show primary action upfront, tuck secondary controls into hover/drawer/popover); **Strict 8pt Spatial Grid** (consistent padding/gap rhythm across cards and sections); **Information Hierarchy** (at most 3 visual weight tiers per card). |
| **不要太死板 / 活潑** | **Asymmetric Bento Grid** (varied card spans breaking rigid equal-column tables); **Tactile Micro-Feedback** (subtle press scale `0.98`, crisp focus/hover surface shift); **Warm Neutral Palette + Single Accent** (off-white/charcoal surfaces with one disciplined brand accent). |
| **科技感 / 專業感** | **Dark-First High-Contrast Telemetry UI** (deep slate canvas, muted secondary labels, crisp semantic status accents); **Monospace Data Accents** (tabular mono font for metrics, timestamps, IDs, shortcuts); **Subtle Glassmorphism / Grid Backdrop** (restrained translucent surface blur over faint structural grid lines). |

### B. Frontend Interaction & Motion
| Vague Cue | High-Signal Domain Terms (with Observable Effect) |
| :--- | :--- |
| **順滑 / 跟手** | **Spring Physics / Deceleration Easing** (`cubic-bezier(0.22, 1, 0.36, 1)` or lightly damped spring—fast start, soft settle, zero robotic linear feel); **Interruptible Transitions** (rapid hover/click reverses smoothly mid-flight without snapping); **GPU-Composited Properties Only** (animate `transform`/`opacity` to stay locked at 60fps). |
| **反應快 / 不卡頓** | **Optimistic UI** (update the screen immediately on click and reconcile/rollback only if the server fails); **Stale-While-Revalidate + Skeleton Shimmer** (render cached data or layout-matched skeletons immediately with zero layout shift); **Debounced / Streaming Feedback** (incremental results instead of a frozen spinner). |
| **轉場自然 / 不突兀** | **Shared-Element Choreography** (list item expands into detail view along a continuous spatial path); **Staggered Entrance** (30–50ms cascading reveal of sibling cards instead of popping all at once). |

### C. Software & System Architecture
| Vague Cue | High-Signal Domain Terms (with Observable Effect) |
| :--- | :--- |
| **穩一點 / 抗壓** | **Idempotency Keys + Bounded Retries with Jitter** (safe re-execution on flaky networks without duplicate writes or thundering herds); **Backpressure & Circuit Breaker** (graceful degradation under overload instead of cascading OOM/timeouts); **Transactional Outbox / Atomic Persistence** (no split-brain between DB state and side effects). |
| **好擴充 / 別寫死** | **Ports & Adapters (Hexagonal Seam)** (isolate core domain logic behind a narrow interface so storage/providers swap cleanly); **Config-Driven Registry / Plugin Hook** (add new variants by registering data/handlers rather than editing central `switch` trees); **Single Source of Truth (SSOT) Schema** (derive validation, types, and UI contracts from one definition). |
| **輕量快速** | **Local-First / Zero-Hop Cache** (sub-millisecond local reads with background sync); **Lazy Initialization & Streaming I/O** (defer heavy startup work and process chunks without buffering whole payloads in memory). |

### D. Product IA, Copy & Media / Video
| Vague Cue | High-Signal Domain Terms (with Observable Effect) |
| :--- | :--- |
| **好懂 / 不官腔** | **Conclusion-First Pyramid (BLUF)** (state the answer/value in line 1, supporting details below); **Active-Voice Microcopy** (action-oriented labels like "Sync now" instead of passive "Submission processing"); **Concrete-Before-Abstract** (lead with a real scenario or before/after example). |
| **節奏明快 / 有記憶點** | **Hook-in-3-Seconds Pacing** (open directly on the visual payoff or tension before explaining context); **Visual Contrast Beat** (alternate tight focal close-ups with wide structural overviews every 3–5s); **Audio-Visual Accent Sync** (align key transitions and typography reveals to beat/emphasis markers). |

---

## 4. Guardrails & Anti-Patterns

- **Never jargon-dump:** Dropping terms like "Brutalism" or "CQRS" without a concrete, observable sentence fails the protocol.
- **Never ignore repo reality:** Do not propose glassmorphism + heavy animation in a terminal/minimal static doc site or propose microservices for a single-user local CLI.
- **Never over-trigger:** If the user says *"change the button border-radius to 8px and fix the click handler"*, skip this skill completely.
- **Never discard the lock:** Every locked term must visibly shape the implementation and show up in your verification pass (unit tests, runtime checks, or visual screenshots).
