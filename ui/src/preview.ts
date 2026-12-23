// SPDX-License-Identifier: AGPL-3.0-or-later
//
// A panel's unconfirmed change, shown on the part while the panel is open:
// made once, edited as the fields change, and undone on Cancel. Kept free of
// the page so it can be tested on its own (ui/tests/preview.test.mjs).

export class Preview {
  private steps = 0;
  private feature: number | null = null;
  private running: Promise<void> | null = null;
  private again = false;

  private readonly send: (feature: number | null) => Promise<number | null>;
  private readonly undo: () => Promise<void>;

  /**
   * `send` applies what the panel says now: a new feature for `null`, else an
   * edit of that one. It returns the feature's id, or null if there was
   * nothing to send. `undo` takes one change back.
   */
  constructor(send: (feature: number | null) => Promise<number | null>, undo: () => Promise<void>) {
    this.send = send;
    this.undo = undo;
  }

  /** Whether the part shows something that is not confirmed yet. */
  get applied(): boolean {
    return this.steps > 0;
  }

  /** Sends the fields; changes that arrive meanwhile are merged into one. */
  update(): Promise<void> {
    if (this.running) {
      this.again = true;
      return this.running;
    }
    const run = async (): Promise<void> => {
      do {
        this.again = false;
        const made = await this.send(this.feature);
        if (made === null) continue;
        this.feature = made;
        this.steps += 1;
      } while (this.again);
    };
    this.running = run().finally(() => {
      this.running = null;
    });
    return this.running;
  }

  /** Takes every change back. The next update starts afresh. */
  async drop(): Promise<void> {
    this.again = false;
    // Let a send in flight finish, so its change is undone too.
    await this.running?.catch(() => undefined);
    const steps = this.steps;
    this.steps = 0;
    this.feature = null;
    for (let i = 0; i < steps; i++) await this.undo();
  }
}
