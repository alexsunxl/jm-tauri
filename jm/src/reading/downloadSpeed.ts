const WINDOW_MS = 750;

export class DownloadSpeedWindow {
  private samples: Array<{ at: number; bytes: number }> = [];

  record(bytes: number, now: number) {
    if (!Number.isFinite(bytes) || bytes <= 0) return;
    this.samples = this.samples.filter(({ at }) => at > now - WINDOW_MS);
    this.samples.push({ at: now, bytes });
  }

  getSpeed(now: number) {
    const cutoff = now - WINDOW_MS;
    let bytes = 0;
    for (const sample of this.samples) {
      if (sample.at > cutoff && sample.at <= now) bytes += sample.bytes;
    }
    return (bytes * 1000) / (WINDOW_MS * 1024);
  }
}
