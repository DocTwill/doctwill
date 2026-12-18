"""Generate a training slide with a title, a movie containing words, and a tone.

Run without arguments for local inventory. A provider argument explicitly sends
the generated recording and can incur a charge.
"""

import argparse
import io
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

import doctwill
from pptx import Presentation
from pptx.util import Inches


def generate():
    with TemporaryDirectory() as directory:
        movie = Path(directory) / "scene.mp4"
        subprocess.run(
            [
                "ffmpeg",
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=blue:size=640x360:rate=25,drawtext=text='Scene 42':fontcolor=white:fontsize=56:x=120:y=130",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440",
                "-t",
                "3",
                "-threads",
                "2",
                "-c:v",
                "libx264",
                "-c:a",
                "aac",
                str(movie),
            ],
            check=True,
            timeout=30,
        )
        deck = Presentation()
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        slide.shapes.add_textbox(Inches(1), Inches(0.2), Inches(8), Inches(1)).text = "Sound and light"
        slide.shapes.add_movie(
            str(movie), Inches(1), Inches(1.5), Inches(8), Inches(4.5), mime_type="video/mp4"
        )
        data = io.BytesIO()
        deck.save(data)
        return data.getvalue()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--video", choices=("openai", "gemini", "vertex-gemini"))
    args = parser.parse_args()
    doc = doctwill.load_bytes("lesson.pptx", generate(), video=args.video, max_video_seconds=10)
    print(doc.content)
    print(doc.metadata.get("media"))
    if args.video:
        print(doc.readings)
        print(doc.metadata.get("video"), doc.metadata.get("token_usage"))
    for warning in doc.warnings:
        print(warning)
