#!/usr/bin/env python3
"""Speaker diarization for Humla on Linux, using sherpa-onnx.

The Rust sidecar invokes this with a 16 kHz mono WAV and prints one JSON array
of {start, end, speaker} turns on stdout.
"""

from __future__ import annotations

import argparse
import json
import wave

import numpy as np
import sherpa_onnx


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--wav", required=True)
    parser.add_argument("--base", required=True)
    parser.add_argument("--num-speakers", type=int, default=-1)
    parser.add_argument("--threshold", type=float, default=0.9)
    args = parser.parse_args()

    with wave.open(args.wav, "rb") as wav:
        if wav.getframerate() != 16000 or wav.getnchannels() != 1 or wav.getsampwidth() != 2:
            raise ValueError("expected 16 kHz mono 16-bit WAV")
        audio = np.frombuffer(wav.readframes(wav.getnframes()), dtype=np.int16)
        audio = audio.astype(np.float32) / 32768.0

    config = sherpa_onnx.OfflineSpeakerDiarizationConfig(
        segmentation=sherpa_onnx.OfflineSpeakerSegmentationModelConfig(
            pyannote=sherpa_onnx.OfflineSpeakerSegmentationPyannoteModelConfig(
                model=args.base + "/sherpa-onnx-pyannote-segmentation-3-0/model.onnx",
                window_shift_ratio=0.1,
            ),
        ),
        embedding=sherpa_onnx.SpeakerEmbeddingExtractorConfig(
            model=args.base + "/models/nemo_en_titanet_small.onnx"
        ),
        clustering=sherpa_onnx.FastClusteringConfig(
            num_clusters=args.num_speakers if args.num_speakers > 0 else -1,
            threshold=args.threshold,
        ),
        min_duration_on=0.3,
        min_duration_off=0.5,
    )
    if not config.validate():
        raise RuntimeError("invalid diarization model configuration")

    result = sherpa_onnx.OfflineSpeakerDiarization(config).process(audio)
    turns = [
        {
            "start": round(float(turn.start), 3),
            "end": round(float(turn.end), 3),
            "speaker": int(turn.speaker),
        }
        for turn in result.sort_by_start_time()
    ]
    print(json.dumps(turns))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
