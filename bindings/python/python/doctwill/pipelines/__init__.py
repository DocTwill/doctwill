"""Legacy item views over native DocTwill conversions."""

from ..compat import UnifiedDocumentLoader


class ItemLoader:
    def __init__(self, path, ocr=None):
        self.path = path
        self.loader = UnifiedDocumentLoader(ocr_provider=ocr, judge="none")
        self._layout_sources = False

    def convert_to_json(self, extract_images=False, ocr_images=False, show_progress=False):
        doc = self.loader.load(self.path, extract_images=extract_images, ocr_images=ocr_images)
        items = doc.json_content
        if not self._layout_sources:
            items = [{k: v for k, v in item.items() if k not in ("source", "bbox")} for item in items]
        return {"content": items, "metadata": doc.to_dict()["metadata"], "images": doc.images}

    def close(self):
        self.loader = None
