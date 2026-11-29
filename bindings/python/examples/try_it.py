"""The seven texts of the model card (https://huggingface.co/algoprog/hydor-suggest-49m), through the Python package.

    python try_it.py                   # downloads the small model (314 MB) once, into the cache folder of the engine host
    GRAYLING_MODEL_DIR=/path/to/hydor-suggest-49m python try_it.py     # a folder you have already
"""

import os
import sys

from grayling import Engine, download

TEXTS = [
    "Please let me know if you have any ques",  # English, a word half typed
    "Buenos días, quería preguntarte si podrías enviarme el docu",  # Spanish
    "Können Sie mir bitte die Unterla",  # German
    "Je vous remercie pour votre réponse rapi",  # French
    "Hvala vam na pomoći, javit ću vam se uskoro s više informa",  # Croatian
    "Dziękuję bardzo za pomo",  # Polish
    "Thank you for your ",  # ends with a space: the next word
]

# "greedy" is how the card measures how sure it is (the chance along the decoded tokens); the default, "marg", is the chance of the whole word
# over all its spellings, which is what the apps use.
word_conf = sys.argv[1] if len(sys.argv) > 1 else "marg"
engine = Engine.load(os.environ.get("GRAYLING_MODEL_DIR") or download(progress=lambda done, total, name: print(f"\r{done >> 20} of {total >> 20} MB", end="", file=sys.stderr)), word_conf=word_conf)
for text in TEXTS:
    r = engine.suggest({"surface": "text", "text": text, "precision": 0.3})
    print(repr(text))
    print(f"   word={r['word']!r}  confidence={r['conf']:.2f}  needed={r['theta']:.2f}  show={r['show']}")
    print(f"   next word={r['next']!r}  show={r['show_next']}")
