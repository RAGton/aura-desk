import { describe, expect, it, vi } from "vitest";
import { extractSentence, stripSpeechMarkup, AuraSpeechQueue } from "./auraSpeechQueue";
import type { AuraAudioPlayer } from "./auraAudioPlayer";

const { synthesizeMock } = vi.hoisted(() => ({
  synthesizeMock: vi.fn(
    async (_text: string, _opts: unknown, onChunk?: (chunk: Uint8Array) => void) => {
      onChunk?.(new Uint8Array([1, 2]));
      return 2;
    }
  ),
}));

vi.mock("./auraVoiceService", () => ({
  synthesizeAuraPcm: synthesizeMock,
}));

describe("extractSentence", () => {
  it("extracts a complete sentence and keeps the rest", () => {
    const result = extractSentence("Olá! Como você está?");
    expect(result?.sentence).toBe("Olá!");
    expect(result?.rest).toBe("Como você está?");
  });

  it("waits for a terminator", () => {
    expect(extractSentence("Sem ponto final ainda")).toBeNull();
  });

  it("does not split on an abbreviation inside a word", () => {
    // "Dr. Silva" — the terminator is followed by a letter, not whitespace.
    expect(extractSentence("Dr. Silva")).toBeNull();
  });

  it("breaks a very long run without punctuation", () => {
    const long = "a".repeat(300);
    const result = extractSentence(long);
    expect(result).not.toBeNull();
    expect(result!.sentence.length).toBeGreaterThan(0);
    expect(result!.rest.length).toBeGreaterThan(0);
  });

  it("prefers a clause boundary when breaking a long sentence", () => {
    const long = `${"palavra ".repeat(20)}e ${"outra ".repeat(20)}fim`;
    const result = extractSentence(long);
    expect(result).not.toBeNull();
    expect(result!.sentence.length).toBeLessThan(240);
  });
});

describe("stripSpeechMarkup", () => {
  it("removes code fences, links and emphasis", () => {
    const raw = "Veja `código` e [a documentação](https://exemplo.com) **forte**.";
    expect(stripSpeechMarkup(raw)).toBe("Veja código e a documentação forte.");
  });

  it("collapses whitespace and newlines", () => {
    expect(stripSpeechMarkup("linha um\n\nlinha   dois")).toBe("linha um linha dois");
  });

  it("drops image markdown entirely", () => {
    expect(stripSpeechMarkup("antes ![alt](img.png) depois")).toBe("antes depois");
  });
});

/** Minimal player double that records what it was asked to play. */
function createPlayerStub() {
  const played: Uint8Array[] = [];
  const player = {
    play: (chunk: Uint8Array) => {
      played.push(chunk);
    },
    stop: vi.fn(),
    reset: vi.fn(),
    resume: vi.fn(async () => {}),
    get isPlaying() {
      return false;
    },
  } as unknown as AuraAudioPlayer & { played: Uint8Array[] };
  (player as unknown as { played: Uint8Array[] }).played = played;
  return player;
}

describe("AuraSpeechQueue", () => {
  it("synthesizes complete sentences as soon as they arrive", async () => {
    const player = createPlayerStub();
    synthesizeMock.mockClear();

    const queue = new AuraSpeechQueue({
      voice: "pf_dora",
      speed: 1,
      player,
    });

    queue.push("Olá. Como vai?");
    await queue.flush();

    expect(synthesizeMock).toHaveBeenCalledTimes(2);
    expect((synthesizeMock.mock.calls[0] as unknown[])[0]).toBe("Olá.");
    expect((synthesizeMock.mock.calls[1] as unknown[])[0]).toBe("Como vai?");
    expect(player.played).toHaveLength(2);
  });

  it("stops and clears pending work", () => {
    const player = createPlayerStub();
    const queue = new AuraSpeechQueue({ voice: "pf_dora", speed: 1, player });

    queue.push("Uma frase. Outra frase.");
    queue.stop();

    expect(player.stop).toHaveBeenCalled();
    expect(queue.isStopped).toBe(true);
  });

  it("resumes speaking cleanly after stop() followed by reset()", async () => {
    const player = createPlayerStub();
    synthesizeMock.mockClear();

    const queue = new AuraSpeechQueue({ voice: "pf_dora", speed: 1, player });
    queue.stop();
    expect(queue.isStopped).toBe(true);

    queue.reset();
    expect(queue.isStopped).toBe(false);
    queue.push("Voltou a falar.");
    await queue.flush();

    expect(synthesizeMock).toHaveBeenCalledTimes(1);
    expect((synthesizeMock.mock.calls[0] as unknown[])[0]).toBe("Voltou a falar.");
    expect(player.played).toHaveLength(1);
  });

  it("transitions back to idle via player onIdle callback after playback completes", async () => {
    let idleCb: (() => void) | null = null;
    let playing = true;
    const player = {
      ...createPlayerStub(),
      get isPlaying() {
        return playing;
      },
      setOnIdle: vi.fn((cb: (() => void) | null) => {
        idleCb = cb;
      }),
    } as unknown as AuraAudioPlayer;

    const states: string[] = [];
    const queue = new AuraSpeechQueue({
      voice: "pf_dora",
      speed: 1,
      player,
      onStateChange: (s) => states.push(s),
    });

    queue.push("Frase final.");
    await queue.flush();
    expect(states).toContain("speaking");
    expect(queue.isSpeaking).toBe(true);

    playing = false;
    (idleCb as (() => void) | null)?.();
    expect(queue.isSpeaking).toBe(false);
    expect(states[states.length - 1]).toBe("idle");
  });

  it("aborts in-flight synthesis on stop() and immediately plays new speech after reset() + push() (replay)", async () => {
    const player = createPlayerStub();
    let capturedSignal: AbortSignal | undefined;
    let resolveFirst: ((bytes: number) => void) | null = null;
    let callCount = 0;

    synthesizeMock.mockImplementation(
      async (
        _text: string,
        _opts: unknown,
        onChunk?: (c: Uint8Array) => void
      ) => {
        callCount += 1;
        if (callCount === 1) {
          capturedSignal = (_opts as { signal?: AbortSignal } | undefined)?.signal;
          return new Promise<number>((resolve) => {
            resolveFirst = resolve;
          });
        }
        onChunk?.(new Uint8Array([0x01, 0x02, 0x03, 0x04]));
        return 4;
      }
    );

    const queue = new AuraSpeechQueue({ voice: "pf_dora", speed: 1, player });
    queue.push("Primeira fala longa.");
    await Promise.resolve();
    expect(capturedSignal?.aborted).toBe(false);

    // User clicks stop/replay while first synthesis is still in flight
    queue.stop();
    expect(capturedSignal?.aborted).toBe(true);
    queue.reset();
    queue.push("Segunda fala de replay.");

    // Unblock first promise after abort; queue must still drain the replay sentence
    (resolveFirst as ((bytes: number) => void) | null)?.(0);
    await queue.flush();

    expect(callCount).toBe(2);
    expect(player.played).toHaveLength(1);
  });
});
