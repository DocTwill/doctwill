import doctwill
import pytest


@pytest.mark.parametrize("option", ["include_slide_notes", "location_markers"])
@pytest.mark.parametrize("batch", [True, False])
def test_document_options_cannot_be_silently_ignored_in_chunks(option, batch):
    with pytest.raises(ValueError, match=option):
        if batch:
            list(doctwill.convert_all([b"Hello world"], to="chunks", **{option: True}))
        else:
            doctwill.convert(b"Hello world", to="chunks", **{option: True})
