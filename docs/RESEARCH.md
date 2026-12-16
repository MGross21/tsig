# Estimating time signature from audio

How tsig turns a waveform into a meter, tempo and key: what the literature does, what tsig does differently, and how well it works.

## The problem

A time signature is notation, not a physical property of sound. The audio holds evidence for a hierarchy of pulses: a fast *tatum* (subdivision), a felt *tactus* (beat) and a slow *measure* (bar). Estimating the signature means finding three things:

1. **Beat period**: how fast the pulse is.
2. **Grouping**: how many beats make a bar (2, 3, 4, 5, 7).
3. **Subdivision**: whether each beat splits in two (simple meter: 2/4, 3/4, 4/4) or in three (compound meter: 6/8, 12/8).

Some of the answers are ambiguous even to trained listeners. 2/4 and 4/4 differ only in notation. 6/8 at a fast tempo is often heard as 3/4. And the felt beat can sit at different levels of the hierarchy, which is why tempo estimates are often off by a factor of two (*octave errors*). tsig reports exact signatures, and also scores "felt" agreement, which counts 6/8 and 12/8 (or 2/4 and 4/4) as the same meter.

## Prior work

| Approach | Representative work | Idea |
| --- | --- | --- |
| Onset autocorrelation | Uhle & Herre 2003; Scheirer 1998 (comb filters) | Bar length shows up as a peak in the periodicity of the onset envelope. |
| Beat-level features + classifier | Gouyon & Herrera 2003; Varewyck et al. 2013 | Compute features per beat, then classify duple vs triple with an SVM. |
| Self-similarity | Pikrakis et al. 2004; Coyle & Gainza 2007 (ASM); Gainza 2009 (BSM) | Bars repeat, so the diagonals of a beat- or bar-synchronous similarity matrix reveal the bar length. Gainza reports about 95% on 361 songs. |
| Probabilistic metrical models | Klapuri, Eronen & Astola 2006; Böck, Krebs & Widmer 2016 (madmom DBN) | Hidden Markov models jointly track tatum, beat and bar phase. |
| Beat tracking | Ellis 2007 (dynamic programming); Grosche & Müller 2011 (PLP) | The beats come from a cost function that trades onset strength against tempo consistency. |
| Deep learning | Abimbola, Kostrzewa & Kasprowski 2024 (ResNet18, Meter2800) | Spectrogram classifiers: about 88% on 3 vs 4, much lower on 5 and 7. A 2025 SVM with stem separation reports 94% on four classes. |
| Music theory | Lerdahl & Jackendoff 1983 (GTTM) | Metrical well-formedness: a position's strength is the number of pulse levels that coincide on it. |
| Key | Krumhansl & Kessler 1982 | Correlate a pitch-class profile with 24 rotated probe-tone profiles. |

The survey by Abimbola et al. (Sensors, 2021) collects most of the classical results. They are hard to compare because every paper uses its own data.

## What tsig does

Everything is **causal**. The estimate at time *t* uses only audio before *t*, computed on a sliding 20 s window every 0.5 s. That is a deliberate constraint: the interface shows what a listener could know at that moment, and the same code would run on a live input. It also costs accuracy at the start of a song and around meter changes.

### 1. Frontend

- Short STFT (about 46 ms Hann window, 100 frames/s). Log-compressed magnitude `ln(1 + 1000|X|)`.
- **Onset strength**: SuperFlux-style spectral flux. Each bin's rise is measured against a 3-bin maximum of the previous frame, which suppresses vibrato, then half-wave rectified and summed over 30 Hz–10 kHz. A separate low-band flux below 160 Hz tracks kick drums and bass.
- **Chroma** from a 4× longer FFT (about 186 ms), because the short window's 21 Hz bins cannot resolve semitones below about 700 Hz. Bins in 100 Hz–2 kHz are folded to pitch classes with a `cos²` weight that peaks at semitone centres.
- **Novelty**: the onset curve minus a centred 0.3 s moving average, rectified and scaled to unit variance.

### 2. Tempo

Autocorrelation of the novelty curve over 40–240 BPM, weighted by a log-Gaussian perceptual prior (centred at 120 BPM, one octave wide, after Ellis). A **continuity prior** doubles the weight near the previous window's period. This stops the tracker hopping between metrical levels from window to window, which was the main cause of flickering BPM readings.

### 3. Beats

Ellis's dynamic program: `C(t) = O(t) + max_τ [C(τ) − α·ln²((t−τ)/P)]` with α = 100, searched over `τ ∈ [t − 2P, t − P/2]`. Backtracking starts from the best score in the last beat period.

### 4. Meter: hypotheses scored on a beat grid

The tracked pulse might be the quarter, the eighth or the dotted quarter, so each candidate meter is a set of **hypotheses**: a signature and the level the tracked beat sits at. There are ten: 4/4 at the half, quarter and eighth; 3/4 at the quarter and eighth; 6/8 at the dotted quarter and eighth; 12/8; 5/4; 7/4.

Each hypothesis gets a **GTTM metrical grid**. One tracked beat is split into 12 ticks (12 divides by both 2 and 3), and each tick's weight is the number of pulse levels that coincide there. For 4/4 at the quarter the levels are periods of 48, 24, 12, 6 and 3 ticks, so the beats of a bar weigh `[5, 3, 4, 3]`.

The window is resampled **beat-synchronously**: 12 max-pooled onset bins per beat interval. That makes the analysis robust to tempo drift. A hypothesis's fit, maximised over bar phase, is a weighted sum of:

| Cue | Weight | What it measures |
| --- | --- | --- |
| Subdivision | 0.6 | Pearson correlation of the tick-level onset pattern with the hypothesis's within-beat template (binary vs ternary). |
| Accent | 0.25 | Correlation of onset strength at each beat with the tiled bar template. |
| Low band | 0.35 | The same, for kick and bass onsets. |
| Harmonic change | 0.5 | The same, for the chroma distance entering each beat. Chords tend to change on downbeats. |
| Repetition | 0.7 | Beat similarity matrix (rhythm vectors, cosine similarity): how far the mean similarity at lags of one and two bars sits above the average lag, in standard deviations. |

Log-evidence is `12 · fit + log p(tempo | hypothesis)`. The tempo prior is a log-Gaussian over the notated beat's BPM (for example, 6/8 is centred on a dotted quarter of 70). Each signature takes the evidence of its best hypothesis. Evidence is smoothed with a leaky integrator (20 s memory), then combined with a meter prior (4/4 1.0, 3/4 0.4, 6/8 0.3, 12/8 0.12, 5/4 and 7/4 0.06) and normalised into a posterior.

The **displayed reading** (beat level, BPM, downbeat phase) is chosen within the winning signature *without* the repetition cue. Repetition cannot tell one bar from two: phrases repeat every 8 beats, so the 4/4-at-the-eighth reading always looked best and the BPM came out halved.

### 5. Key

Each frame's chroma is normalised to a distribution and averaged over the window. The result is smoothed with a 45 s leaky integrator and correlated against the 24 rotated Krumhansl–Kessler profiles.

## What I tried and dropped

- **Chroma in the beat similarity matrix.** Gainza-style repetition built on harmony misled the model whenever chords change every bar: the same position one bar later holds a different chord, so similarity at the bar lag was *low*. Rhythm-only similarity scored better on both test suites (14/19 vs 13/19 songs, 7/7 vs 3/7 synthetic tests).
- **One repetition score shared by spans 2, 4 and 8.** This fixed the octave error but erased real evidence that separates 4/4 from 6/8 at the dotted quarter. Splitting "which signature" from "which reading" solved both.
- **A comb (harmonic-sum) tempo salience** in the style of Ellis's TPS2 and TPS3. It fixed some songs (Piano Man) and broke others (Mission: Impossible, a synthetic rock beat). It did not beat the plain prior-weighted autocorrelation overall.
- **A short 2048-point FFT for chroma.** Key accuracy jumped from 0.25 to 0.67 (MIREX score) with the longer pitch window.

## Results

The real-song corpus is 19 commercial recordings, kept locally in `songs/`, which git ignores. Reference meters come from published sheet music and common consensus. The labels are in [`tests/songs.txt`](../tests/songs.txt), and the verdict is the posterior averaged over the whole song.

| Song | Reference | tsig | |
| --- | --- | --- | --- |
| Another One Bites the Dust | 4/4 | 4/4 · 111 BPM | ✓ |
| Billie Jean | 4/4 | 4/4 · 117 BPM | ✓ |
| Get Lucky | 4/4 | 4/4 · 116 BPM | ✓ |
| Swim Good | 4/4 | 4/4 · 107 BPM | ✓ |
| Manic Depression | 3/4 | 3/4 | ✓ |
| Waltz No. 2 (Shostakovich) | 3/4 | 3/4 · 169 BPM | ✓ |
| Waltz of the Flowers | 3/4 | 3/4 · 100 BPM | ✓ |
| Moon River | 3/4 | 4/4 | ✗ |
| Piano Man | 3/4 | 6/8 | ✗ |
| Nothing Else Matters | 6/8 | 6/8 · 48 BPM | ✓ |
| We Are the Champions | 6/8 | 6/8 | ✓ |
| House of the Rising Sun | 6/8 | 4/4 | ✗ |
| Hallelujah (Buckley) | 12/8 | 3/4 | ✗ |
| 15 Step | 5/4 | 5/4 · 189 BPM | ✓ |
| Mission: Impossible | 5/4 | 5/4 · 181 BPM | ✓ |
| Take Five | 5/4 | 4/4 | ✗ |
| Money | 7/4 | 7/4 · 126 BPM | ✓ |
| Solsbury Hill | 7/4 | 7/4 · 103 BPM | ✓ |
| Unsquare Dance | 7/4 | 7/4 · 118 BPM | ✓ |

- **Meter**: 14 of 19 exact (74%). That includes 5 of 6 odd-meter songs, the classes where published classifiers are weakest.
- **Key**: mean MIREX score 0.67 over the 14 songs with a confident key reference.
- **Speed**: about 130–180× real time on one core, so a 4-minute song is analysed in under 2 s. In the interface the analyser is paced to stay 10 s ahead of the playhead.
- **Synthetic suite** (runs in CI): rendered grooves in 4/4, 3/4, 6/8, 5/4 and 7/4, with chord progressions. Every one recovers the exact signature and the tempo within 3.5%, and the progression's key comes out as C major.

The failures fall into known hard cases. Moon River is rubato and vocal-led, with no steady pulse. Piano Man (3/4 at about 180 BPM) and Rising Sun sit on the 3/4–6/8–4/4 boundary, where the beat level is ambiguous. Hallelujah's 12/8 triplet feel is gentle, so the subdivision cue is weak. Take Five's ride pattern swings eighths that the subdivision cue reads as duple.

Nineteen songs is a small corpus. The weights were tuned on it, so expect lower accuracy on unseen music. The synthetic suite guards against regressions but does not prove generality.

## Limitations and next steps

- A source-separated drum stem (as in the 2025 SVM work) would sharpen the accent and subdivision cues.
- 9/8, 5/8, 7/8 groupings (2+2+3) and 2/2 are not modelled.
- A joint HMM over bar phase (as in madmom) would replace the leaky integrator and handle meter changes more cleanly than a 20 s memory.
- Tuning offsets: recordings that are not at A = 440 Hz blur the chroma. Estimating the tuning first would help the key.

## References

- Abimbola, Kostrzewa & Kasprowski, *Time Signature Detection: A Survey*, Sensors 21(19), 2021.
- Abimbola, Kostrzewa & Kasprowski, *Music time signature detection using ResNet18*, EURASIP JASMP, 2024.
- Böck & Widmer, *Maximum filter vibrato suppression for onset detection* (SuperFlux), DAFx 2013.
- Böck, Krebs & Widmer, *Joint beat and downbeat tracking with recurrent neural networks*, ISMIR 2016.
- Coyle & Gainza, *Time signature detection by using a multi-resolution audio similarity matrix*, AES 122, 2007.
- Ellis, *Beat tracking by dynamic programming*, JNMR 36(1), 2007.
- Gainza, *Automatic musical meter detection*, ICASSP 2009.
- Gouyon & Herrera, *Determination of the meter of musical audio signals*, AES 114, 2003.
- Grosche & Müller, *Extracting predominant local pulse information from music recordings*, IEEE TASLP, 2011.
- Klapuri, Eronen & Astola, *Analysis of the meter of acoustic musical signals*, IEEE TASLP 14(1), 2006.
- Krumhansl & Kessler, *Tracing the dynamic changes in perceived tonal organization*, Psychological Review 89(4), 1982.
- Lerdahl & Jackendoff, *A Generative Theory of Tonal Music*, MIT Press, 1983.
- Pikrakis, Antonopoulos & Theodoridis, *Music meter and tempo tracking from raw polyphonic audio*, ISMIR 2004.
- Uhle & Herre, *Estimation of tempo, micro time and time signature from percussive music*, DAFx 2003.
