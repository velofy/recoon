"""Records the computer's sound for five seconds with the soundcard library, and writes the loudest value."""
import sys

import soundcard

speaker = soundcard.default_speaker()
loopback = soundcard.get_microphone(speaker.id, include_loopback=True)
with loopback.recorder(samplerate=48000, channels=2) as recorder:
    sound = recorder.record(numframes=48000 * 5)
with open(sys.argv[1], "w") as out:
    out.write(f"{abs(sound).max():.6f} {len(sound)} {speaker.name}\n")
