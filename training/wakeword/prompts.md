# Getting "hey Thakkali" from other AI voices

Synthetic voices from other systems add speakers and accents that the local TTS lacks. Each file can hold many takes as long as there is about half a second of silence between them. `make import` splits a file into one clip per take and drops takes longer than 1.9 s.

Save the audio (wav, mp3, ogg, m4a; anything ffmpeg reads) to:

- `data/inbox/positive/`: takes of the wake word;
- `data/inbox/negative/`: near misses, which matter as much as the wake word itself.

Then run `make import stats`. File names don't matter, but don't start them with `rec-`, which marks your own recordings.

## Pronunciation to ask for

**Thakkali** (തക്കാളി, "tomato"), IPA /t̪ɐkːaːɭi/:

| part | sound |
|---|---|
| **tha** | soft dental t, tongue on the teeth, no puff of air, not the English "th" in *thin*; short a, as in *but* |
| **kk** | doubled k: hold it for a moment |
| **aa** | long a, as in *father* |
| **ḷi** | retroflex l: tongue curled back, as in Malayalam *keralam* (കേരളം) or *vallam* (വള്ളം); then a short i |

Malayalam stresses the first syllable. When calling someone, the last vowel is often stretched: "Thakkaaleee".

## Gemini (AI Studio → Generate speech, or the Gemini app)

Use the speech generation mode and switch between voices (Kore, Puck, Charon, Aoede, Fenrir and others) across runs. A prompt to start from:

```
Read the following as a native Malayalam speaker from Kerala, speaking English with a natural Kerala accent.
"Thakkali" is the Malayalam word for tomato (തക്കാളി, IPA t̪ɐkːaːɭi): a soft dental t (not "th"), a held
double k, a long "aa", and a retroflex "ḷ" with the tongue curled back, as in "Keralam" and "vallam".
Leave a one-second pause between lines. Vary the tone line by line as written.

Hey Thakkali.            (casual)
Hey Thakkali!            (calling from another room)
Hey, Thakkali.           (tired, low voice)
Hey Thakkali?            (questioning)
Heyy Thakkaali.          (stretched, friendly)
Hey Thakkali.            (quick, mumbled)
Hey Thakkali.            (whispered)
Hey Thakkali!            (excited)
Hey Thakkali.            (elderly speaker)
Hey Thakkali.            (child's voice)
```

Run it again with "a woman from Kochi", "a man from Thrissur", "a teenager from Kozhikode", "an elderly woman from Thiruvananthapuram", and so on. Different speakers matter more than more takes of one speaker.

The same prompt with the lines in Malayalam script often sounds more natural:

```
ഹേയ് തക്കാളി.
ഹേയ് തക്കാളീ!
ഹേ, തക്കാളി.
```

### Negatives (save to data/inbox/negative/)

```
Same speaker and accent, one-second pauses, varied tone:

Thakkali.
Thakkali curry.
Two kilo thakkali venam.
Thakkalikku vila koodi.
Hey Kaali.
Hey Thaali.
Hey Thakkol.
Hey Kelly.
Hey Charlie.
Hey Tequila.
Hey there.
Hey.
Ente thakkali chedi.
Amma, thakkali evide?
Keralam. Vallam. Kallu.
```

## ChatGPT

ChatGPT's read-aloud and voice modes can't be downloaded directly, so record them (`make record` while it plays) or use OpenAI's speech API if you have access. Ask ChatGPT for text written to be spoken, then have it read that text:

```
Write 20 short lines, each "Hey Thakkali" said in a different situation (calling from the kitchen,
sleepy, impatient, cheerful, whispered...). Spell it as it is said in Kerala, with the retroflex ḷ
(as in Keralam): use "Hey Thakkali" and occasionally "Heyy Thakkaaleee". Put a blank line between them.
```

## Your own voice: the most valuable data

Recordings of the people who will actually use it beat everything above. `make record` records 30 three-second takes from your mic into `data/unchecked/positive/`, and `make record-negative` records near misses into `data/unchecked/negative/`. Listen, delete the bad ones, move the good ones to `data/inbox/<kind>/`, and run `make import`. Audacity or a phone works as well; start those file names with `rec-`. Ask family and friends too: different ages, both genders, near and far from the mic, with the TV on. Recordings get 20× more augmentation weight than synthetic clips in training.
