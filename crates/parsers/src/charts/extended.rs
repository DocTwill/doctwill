//! Chart types added in Office 2016, which keep their data apart from the series.
use super::{Cells, Formats, List, MAX_LEVELS, MAX_SERIES, Plan, Series};
use super::{child, children, points, words};
use crate::tree::Node;
use crate::visibility::flagged;
use doctwill_core::Result;
use ooxml_numfmt::DateSystem;
use std::collections::HashMap;

fn kind(series: Node<'_, '_>) -> Option<&'static str> {
    Some(match series.attribute("layoutId")? {
        "boxWhisker" => "box and whisker",
        "clusteredColumn"
            if series
                .descendants()
                .any(|n| n.tag_name().name() == "binning") =>
        {
            "histogram"
        }
        "clusteredColumn" => "column",
        "funnel" => "funnel",
        "paretoLine" => "Pareto",
        "regionMap" => "map",
        "sunburst" => "sunburst",
        "treemap" => "treemap",
        "waterfall" => "waterfall",
        _ => return None,
    })
}

/// The first dimension of one of these types. Its innermost level comes first.
fn dimension<'a>(data: Node<'a, '_>, types: &[&str]) -> Result<List<'a>> {
    let mut found = data.children().filter(|n| {
        let kind = n.attribute("type");
        n.tag_name().name().ends_with("Dim") && kind.is_some_and(|k| types.contains(&k))
    });
    let Some(dimension) = found.next() else {
        return Ok(List::default());
    };
    let inner = child(dimension, "lvl");
    let levels = children(dimension, "lvl").take(MAX_LEVELS).map(points);
    let mut levels = levels.collect::<Result<Vec<_>>>()?;
    levels.reverse();
    Ok(List {
        range: child(dimension, "f")
            .and_then(|n| n.text())
            .unwrap_or("")
            .trim(),
        format: inner.and_then(|n| n.attribute("formatCode")).unwrap_or(""),
        numbers: dimension.tag_name().name() == "numDim",
        levels,
        count: None,
        size: dimension.range().len(),
    })
}

pub(super) fn plan<'a>(
    data: Node<'a, '_>,
    chart: Node<'a, '_>,
    dates: DateSystem,
) -> Result<Plan<'a>> {
    let mut sets: HashMap<_, _> = children(data, "data")
        .filter_map(|n| Some((n.attribute("id")?, Some(n))))
        .collect();
    let mut plan = Plan {
        title: words(child(chart, "title")),
        ..Default::default()
    };
    let Some(area) = child(chart, "plotArea") else {
        return Ok(plan);
    };
    let mut formats = Formats::new(dates);
    for series in area
        .descendants()
        .filter(|n| n.tag_name().name() == "series")
    {
        // A filtered series stays in the file but not in the drawing.
        if series.attribute("hidden").is_some_and(flagged) {
            continue;
        }
        if let Some(kind) = kind(series)
            && plan.kinds.iter().all(|k| k != kind)
        {
            plan.kinds.push(kind.into());
        }
        // The line of a Pareto chart is drawn from another series.
        let set = child(series, "dataId").and_then(|n| sets.get_mut(n.attribute("val")?));
        let Some(set) = set else { continue };
        // Office stores a set for each series. Many series cannot multiply one.
        let set = set.take().filter(|_| plan.series.len() < MAX_SERIES);
        let Some(set) = set else {
            plan.omitted_series += 1;
            continue;
        };
        let labels = dimension(set, &["cat"])?;
        let values = dimension(set, &["val", "size", "colorVal", "colorStr"])?;
        let (shown, formatted) = formats.values(&values);
        let behind = match formatted {
            true => formats.behind(&values, &shown, &shown),
            false => Cells::new(),
        };
        plan.series.push(Series {
            name: words(Some(series)),
            along: Some(0),
            measure: Some(1),
            labels: formats.labels(&labels, "", false).into(),
            stored: [behind, Cells::new()],
            values: shown,
            ranges: [labels.range, values.range, ""],
            ..Default::default()
        });
    }
    let drawn = |axis: &Node<'_, '_>| !axis.attribute("hidden").is_some_and(flagged);
    let (across, up): (Vec<_>, Vec<_>) = children(area, "axis")
        .filter(drawn)
        .partition(|axis| child(*axis, "catScaling").is_some());
    let title = |axis: &Node<'_, '_>| words(child(*axis, "title"));
    let values: Vec<_> = up.iter().map(title).filter(|t| !t.is_empty()).collect();
    plan.axes = vec![
        across.first().map(title).unwrap_or_default(),
        values.join("; "),
    ];
    Ok(plan)
}
