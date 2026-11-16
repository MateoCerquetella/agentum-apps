#!/usr/bin/env python3
"""Speaker diarization for Eardrop on Linux, using sherpa-onnx.

The Rust sidecar invokes this with a 16 kHz mono WAV and prints one JSON array
of {start, end, speaker} turns on stdout.

sherpa-onnx finds the turns. Its own clustering is complete linkage, which keeps
a voice apart whenever one of its turns sounds a little off, so an hour-long
meeting came back as hundreds of speakers. Here every turn is embedded with
WeSpeaker ResNet34 (the embedding pyannote's community-1 uses) and the turns are
grouped with average linkage instead.
"""

from __future__ import annotations

import argparse
import json
import os
import wave

import numpy as np
import sherpa_onnx

RATE = 16000
SEGMENTATION = "sherpa-onnx-pyannote-segmentation-3-0/model.onnx"
EMBEDDING = "models/wespeaker_en_voxceleb_resnet34_LM.onnx"
# Shorter turns embed too noisily to vote; they join the closest voice after.
MIN_VOTING_SECONDS = 1.0
# A voice with less speech than this is a cough, a laugh or a click, not a
# person: it joins the closest voice. Not applied when the speaker count is set.
MIN_VOICE_SECONDS = 5.0
# sherpa-onnx runs on one thread unless told otherwise; an hour of meeting took
# six minutes a stream that way.
THREADS = max(1, min(8, (os.cpu_count() or 2) // 2))


def find_turns(audio: np.ndarray, base: str) -> list[tuple[float, float]]:
    config = sherpa_onnx.OfflineSpeakerDiarizationConfig(
        segmentation=sherpa_onnx.OfflineSpeakerSegmentationModelConfig(
            pyannote=sherpa_onnx.OfflineSpeakerSegmentationPyannoteModelConfig(
                model=f"{base}/{SEGMENTATION}",
                window_shift_ratio=0.1,
            ),
            num_threads=THREADS,
        ),
        embedding=sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=f"{base}/{EMBEDDING}", num_threads=THREADS),
        # Keep every turn apart; the grouping happens below.
        clustering=sherpa_onnx.FastClusteringConfig(num_clusters=-1, threshold=0.01),
        min_duration_on=0.3,
        min_duration_off=0.5,
    )
    if not config.validate():
        raise RuntimeError("invalid diarization model configuration")
    result = sherpa_onnx.OfflineSpeakerDiarization(config).process(audio)
    return [(float(t.start), float(t.end)) for t in result.sort_by_start_time()]


def embed(audio: np.ndarray, turns: list[tuple[float, float]], base: str) -> np.ndarray:
    extractor = sherpa_onnx.SpeakerEmbeddingExtractor(
        sherpa_onnx.SpeakerEmbeddingExtractorConfig(model=f"{base}/{EMBEDDING}", num_threads=THREADS)
    )
    rows = []
    for start, end in turns:
        stream = extractor.create_stream()
        stream.accept_waveform(sample_rate=RATE, waveform=audio[int(start * RATE) : int(end * RATE)])
        stream.input_finished()
        row = np.asarray(extractor.compute(stream), dtype=np.float64)
        rows.append(row / (np.linalg.norm(row) or 1.0))
    return np.array(rows).reshape(len(turns), -1)


def average_linkage(embeddings: np.ndarray, threshold: float, speakers: int) -> list[list[int]]:
    """Merges the two closest groups while their average cosine similarity is at
    least `threshold`, or until `speakers` groups remain when that is set."""
    sim = embeddings @ embeddings.T
    np.fill_diagonal(sim, -np.inf)
    sizes = np.ones(len(embeddings))
    groups = {i: [i] for i in range(len(embeddings))}
    while len(groups) > max(speakers, 1):
        i, j = np.unravel_index(np.argmax(sim), sim.shape)
        if speakers <= 0 and sim[i, j] < threshold:
            break
        merged = (sizes[i] * sim[i] + sizes[j] * sim[j]) / (sizes[i] + sizes[j])
        sim[i, :] = merged
        sim[:, i] = merged
        sim[j, :] = -np.inf
        sim[:, j] = -np.inf
        sim[i, i] = -np.inf
        sizes[i] += sizes[j]
        groups[i] += groups.pop(j)
    return list(groups.values())


def label_turns(turns, embeddings, threshold: float, speakers: int) -> list[int]:
    length = [end - start for start, end in turns]
    voting = [k for k, d in enumerate(length) if d >= MIN_VOTING_SECONDS] or list(range(len(turns)))
    groups = [[voting[k] for k in g] for g in average_linkage(embeddings[voting], threshold, speakers)]
    if speakers <= 0:
        talk = [sum(length[k] for k in g) for g in groups]
        kept = [g for g, t in zip(groups, talk) if t >= MIN_VOICE_SECONDS] or [groups[int(np.argmax(talk))]]
        groups = kept
    centroids = np.array([embeddings[g].mean(axis=0) for g in groups])
    centroids /= np.linalg.norm(centroids, axis=1, keepdims=True)
    label = {k: n for n, g in enumerate(groups) for k in g}
    # Short turns and turns of a dropped voice go to the closest voice.
    for k in range(len(turns)):
        if k not in label:
            label[k] = int(np.argmax(centroids @ embeddings[k]))
    # Number voices in the order they first speak.
    order: dict[int, int] = {}
    for k in range(len(turns)):
        order.setdefault(label[k], len(order))
    return [order[label[k]] for k in range(len(turns))]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--wav", required=True)
    parser.add_argument("--base", required=True)
    parser.add_argument("--num-speakers", type=int, default=-1)
    # Eardrop's community1 threshold: higher keeps more voices apart.
    parser.add_argument("--threshold", type=float, default=0.5)
    args = parser.parse_args()

    with wave.open(args.wav, "rb") as wav:
        if wav.getframerate() != RATE or wav.getnchannels() != 1 or wav.getsampwidth() != 2:
            raise ValueError("expected 16 kHz mono 16-bit WAV")
        audio = np.frombuffer(wav.readframes(wav.getnframes()), dtype=np.int16)
        audio = audio.astype(np.float32) / 32768.0

    turns = find_turns(audio, args.base)
    labels = label_turns(turns, embed(audio, turns, args.base), args.threshold, args.num_speakers) if turns else []
    print(json.dumps([
        {"start": round(start, 3), "end": round(end, 3), "speaker": speaker}
        for (start, end), speaker in zip(turns, labels)
    ]))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
