"""Turns a reference image into ink coverage and separate marks. Nothing here is written to disk."""

import math
import os
from dataclasses import dataclass

# OpenCV reads this once, on import. Its default allows images that would need gigabytes to decode.
os.environ.setdefault("OPENCV_IO_MAX_IMAGE_PIXELS", str(50_000_000))

import cv2
import numpy as np

PNG, JPEG = b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff"
MAX_SIDE = 3000
"""Larger images are reduced. Letters are still far taller than the 200 px that accurate measurement needs."""

MAX_MARKS = 600
"""Matching letters to marks takes time in proportion to both. A photo of a page can hold thousands of specks."""


class UnreadableImage(ValueError):
    pass


@dataclass(frozen=True)
class Mark:
    """One connected area of ink. Coordinates are page pixels, with y pointing down."""

    id: int
    x0: int
    y0: int
    x1: int
    y1: int
    area: int

    @property
    def width(self) -> int:
        return self.x1 - self.x0

    @property
    def height(self) -> int:
        return self.y1 - self.y0


@dataclass(frozen=True)
class Page:
    ink: np.ndarray
    labels: np.ndarray
    marks: dict[int, Mark]
    noise: float
    """Standard deviation of the background, relative to the contrast between background and ink."""

    @property
    def size(self) -> tuple[int, int]:
        return self.ink.shape[1], self.ink.shape[0]


def _shrink(image: np.ndarray) -> np.ndarray:
    scale = MAX_SIDE / max(image.shape[:2])
    return image if scale >= 1 else cv2.resize(image, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)


def decode(data: bytes) -> np.ndarray:
    """Grayscale image as floats from 0 to 1."""
    if not data.startswith((PNG, JPEG)):
        raise UnreadableImage("Choose a PNG or JPG image.")
    # IMREAD_UNCHANGED keeps transparency but ignores the rotation that phones store in JPEGs.
    flag = cv2.IMREAD_UNCHANGED if data.startswith(PNG) else cv2.IMREAD_COLOR
    try:
        image = cv2.imdecode(np.frombuffer(data, np.uint8), flag)
    except cv2.error:
        image = None
    if image is None or min(image.shape[:2]) < 8:
        raise UnreadableImage("This image is damaged, too small, or larger than 50 megapixels.")
    image = _shrink(image.astype(np.float32) / np.iinfo(image.dtype).max)
    if image.ndim == 2:
        return image
    gray = cv2.cvtColor(image[:, :, :3], cv2.COLOR_BGR2GRAY)
    if image.shape[2] == 4:
        alpha = image[:, :, 3]
        opaque = gray[alpha > 0.5]
        # Light artwork on a transparent page would vanish on white.
        paper = 0.0 if opaque.size and opaque.mean() > 0.5 else 1.0
        gray = gray * alpha + paper * (1 - alpha)
    return gray


def _otsu(values: np.ndarray) -> float:
    scaled = np.clip(values * 255, 0, 255).astype(np.uint8)
    return cv2.threshold(scaled, 0, 255, cv2.THRESH_BINARY | cv2.THRESH_OTSU)[0] / 255


def _flatten_background(gray: np.ndarray, background: np.ndarray) -> np.ndarray:
    """Remove slow lighting changes by fitting a quadratic surface to the background."""
    height, width = gray.shape
    step = max(1, max(height, width) // 200)
    ys, xs = np.mgrid[0:height:step, 0:width:step]
    keep = background[::step, ::step]
    if keep.sum() < 50:
        return gray

    def terms(x, y):
        u, v = x / width - 0.5, y / height - 0.5
        return np.stack([np.ones_like(u), u, v, u * v, u * u, v * v], axis=-1)

    fit, *_ = np.linalg.lstsq(terms(xs[keep], ys[keep]), gray[::step, ::step][keep], rcond=None)
    full_y, full_x = np.mgrid[0:height, 0:width]
    surface = (terms(full_x, full_y) @ fit).astype(np.float32)
    level = np.median(surface)
    # Light falls on paper and ink alike, so dividing restores both. On a dark page that would amplify noise.
    return gray * (level / surface) if surface.min() > 0.2 else gray - (surface - level)


def to_ink(gray: np.ndarray) -> tuple[np.ndarray, float]:
    """Ink coverage from 0 to 1, and the background noise."""
    border = np.concatenate([gray[0], gray[-1], gray[:, 0], gray[:, -1]])
    # Letters rarely cover most of the border, so its brightness tells which side is the page.
    inverted = np.median(border) < _otsu(gray)
    background = gray < _otsu(gray) if inverted else gray > _otsu(gray)
    # Skips the blurred edge pixels, which would pull the surface toward the ink.
    background = cv2.erode(background.astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
    gray = _flatten_background(gray, background)
    if inverted:
        gray = 1 - gray
    dark = gray < _otsu(gray)
    if not dark.any() or not background.any():
        raise UnreadableImage("No text was found in this image.")
    paper = float(np.median(gray[background]))
    core = cv2.erode(dark.astype(np.uint8), np.ones((3, 3), np.uint8)) > 0
    solid = float(np.median(gray[core if core.any() else dark]))
    contrast = paper - solid
    if contrast < 0.1:
        raise UnreadableImage("The text and background are too similar. Use an image with more contrast.")
    # A small margin at each end absorbs noise, so that paper reads as exactly 0 and ink as exactly 1.
    margin = min(0.1, float(gray[background].std()) / contrast * 2)
    ink = ((paper - gray) / contrast - margin) / (1 - 2 * margin)
    return np.clip(ink, 0, 1), float(gray[background].std()) / contrast


def rotate(ink: np.ndarray, degrees: float) -> np.ndarray:
    """Rotate counter-clockwise on a page large enough to keep the corners."""
    if degrees == 0:
        return ink
    height, width = ink.shape
    radians = math.radians(abs(degrees))
    new_width = math.ceil(width * math.cos(radians) + height * math.sin(radians))
    new_height = math.ceil(width * math.sin(radians) + height * math.cos(radians))
    matrix = cv2.getRotationMatrix2D(((width - 1) / 2, (height - 1) / 2), degrees, 1)
    matrix[:, 2] += (new_width - width) / 2, (new_height - height) / 2
    return cv2.warpAffine(ink, matrix, (new_width, new_height), flags=cv2.INTER_LINEAR)


def coarse_skew(ink: np.ndarray) -> float:
    """Angle that lines the text up with the page, to the nearest half degree."""
    scale = min(1.0, 600 / max(ink.shape))
    small = cv2.resize(ink, None, fx=scale, fy=scale, interpolation=cv2.INTER_AREA)

    def sharpness(degrees: float) -> float:
        # Level text makes the ink per row change abruptly at baselines and x-heights.
        return float((np.diff(rotate(small, degrees).sum(axis=1)) ** 2).sum())

    angles = [i / 2 for i in range(-30, 31)]
    best = max(angles, key=lambda a: (sharpness(a), -abs(a)))
    # Short words can score slightly better when tilted, so a small gain is not evidence of skew.
    return best if sharpness(best) > 1.15 * sharpness(0) else 0.0


def find_marks(ink: np.ndarray, noise: float) -> Page:
    count, labels, stats, _ = cv2.connectedComponentsWithStats((ink >= 0.5).astype(np.uint8), connectivity=8)
    marks = {}
    # A speck is far smaller than any dot or accent in the same text.
    largest = max((int(stats[i, cv2.CC_STAT_HEIGHT]) for i in range(1, count)), default=0)
    smallest_area = max(4.0, (0.04 * largest) ** 2)
    for i in range(1, count):
        x, y, w, h, area = (int(v) for v in stats[i])
        if area >= smallest_area:
            marks[i] = Mark(i, x, y, x + w, y + h, area)
    if not marks:
        raise UnreadableImage("No text was found in this image.")
    if len(marks) > MAX_MARKS:
        raise UnreadableImage("This image has too much detail. Crop it to a few words of text.")
    return Page(ink, labels, marks, noise)
