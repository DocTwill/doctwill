//! XML, HTML, RTF and mail: what a reader must find again in the text.
use doctwill::{Document, Error, Format, Kind, Loader};

fn read(name: &str, text: &str) -> Document {
    Loader::default()
        .load_bytes(name, text.as_bytes().to_vec())
        .unwrap()
}

fn kinds(doc: &Document, kind: Kind) -> Vec<&str> {
    doc.blocks
        .iter()
        .filter(|b| b.kind == kind)
        .map(|b| doc.block_text(b).unwrap())
        .collect()
}

#[test]
fn xml_values_keep_their_path_name_and_attributes() {
    let doc = read(
        "order.xml",
        r#"<?xml version="1.0"?><!-- draft --><?print no?>
<o:order xmlns:o="urn:o" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
  xsi:schemaLocation="a b" number="7">
  <o:buyer><o:name>A &amp; B</o:name><o:place><city>Hsinchu</city></o:place></o:buyer>
  <line><price currency="EUR">5</price><note><![CDATA[<3 & more]]></note></line>
  <line><price currency="EUR">6</price><empty/><gift wrap="red"/></line>
</o:order>"#,
    );
    assert_eq!(
        doc.content,
        "**/order**  \n@number: 7  \nbuyer/name: A & B  \nbuyer/place/city: Hsinchu\n\n\
         **/order/line[1]**  \nprice: 5 [currency=EUR]  \nnote: <3 & more\n\n\
         **/order/line[2]**  \nprice: 6 [currency=EUR]  \ngift: [wrap=red]"
    );
    assert_eq!(doc.blocks.len(), 3);
}

#[test]
fn xml_names_are_data_even_when_html_hides_them() {
    let doc = read(
        "car.xml",
        "<car><style>Coupe</style><head>Turbo</head><script>Latin</script><template>T1</template>\
         <seat hidden=\"no\">4</seat></car>",
    );
    assert_eq!(
        doc.content,
        "**/car**  \nstyle: Coupe  \nhead: Turbo  \nscript: Latin  \ntemplate: T1  \nseat: 4 [hidden=no]"
    );
    // A database dump also says table, row and field.
    let doc = read(
        "dump.xml",
        r#"<db><table name="pump"><row><field name="id">1</field><field name="it's">2</field></row></table></db>"#,
    );
    assert!(doc.content.contains("@name: pump"), "{}", doc.content);
    assert!(doc.content.contains("field[@name='id']: 1"));
    assert!(doc.content.contains("field[2]: 2 [name=it's]"));
    assert!(doc.tables.is_empty());
}

fn records(count: usize, row: impl Fn(usize) -> String) -> Document {
    let rows: String = (1..=count).map(row).collect();
    read("data.xml", &format!("<set><as>May</as>{rows}</set>"))
}

#[test]
fn xml_runs_of_short_records_become_a_grid_with_their_paths() {
    let row = |i| {
        format!(
            "<row id=\"{i}\"><name>N{i}</name><at><x>{}</x></at></row>",
            i * 2
        )
    };
    let doc = records(10, row);
    assert_eq!(doc.tables.len(), 1);
    assert_eq!((doc.tables[0].rows, doc.tables[0].columns), (11, 4));
    assert!(doc.content.starts_with(
        "**/set**  \nas: May\n\n| /set/row | @id | name | at/x |\n| --- | --- | --- | --- |\n\
         | /set/row[1] | 1 | N1 | 2 |\n"
    ));
    assert!(doc.content.ends_with("| /set/row[10] | 10 | N10 | 20 |"));

    for (count, row) in [
        (9, Box::new(row) as Box<dyn Fn(usize) -> String>),
        // Fields that repeat, hold lines of text or are long have no cell.
        (12, Box::new(|i| format!("<row><a>{i}</a><a>x</a></row>"))),
        (
            12,
            Box::new(|i| format!("<row><a>{i}</a><b>one\ntwo</b></row>")),
        ),
        (
            12,
            Box::new(|i| format!("<row><a>{i}</a><b>{}</b></row>", "long ".repeat(40))),
        ),
        // Records without common fields would leave most cells empty.
        (12, Box::new(|i| format!("<row><a{i}>1</a{i}></row>"))),
    ] {
        let doc = records(count, row);
        assert!(doc.tables.is_empty(), "{}", doc.content);
        assert!(doc.content.contains("**/set/row[9]**") || doc.content.contains("row[9]/a9: 1"));
    }
}

#[test]
fn xml_grids_respect_the_cell_limit() {
    let mut loader = Loader::default();
    loader.options.limits.max_cells = 20;
    let rows = "<r><a>1</a><b>2</b></r>".repeat(12);
    let doc = loader
        .load_bytes("data.xml", format!("<set>{rows}</set>").into_bytes())
        .unwrap();
    assert!(doc.tables.is_empty());
    assert!(doc.content.contains("**/set/r[12]**  \na: 1  \nb: 2"));
    let cells = "<td>1</td>".repeat(30);
    assert!(matches!(
        loader.load_bytes(
            "t.xml",
            format!("<table><tr>{cells}</tr></table>").into_bytes()
        ),
        Err(Error::Limit("max_cells", 20))
    ));
}

#[test]
fn xml_documents_read_as_text() {
    let doc = read(
        "paper.xml",
        r##"<article xmlns:xlink="http://www.w3.org/1999/xlink"><front><article-meta><title-group>
<article-title>On <i>E. coli</i></article-title></title-group></article-meta></front>
<body><sec id="s1"><label>1</label><title>Growth</title>
<p>Fast <xref ref-type="bibr" rid="b1">[1]</xref>, see
   <ext-link xlink:href="https://example.test/d">the data</ext-link> and <xref rid="b1"/>.</p>
<p>H<sub>2</sub>O <math><msubsup><mi>x</mi><mn>1</mn><mn>2</mn></msubsup></math><fn><p>Note.</p></fn></p>
<list list-type="order"><list-item><p>One</p><list><list-item><p>Deep</p></list-item></list></list-item>
<list-item><label>(b)</label><p>Two</p></list-item></list>
<code>a
  b</code><note><p>Mind the gap.</p></note></sec></body></article>"##,
    );
    assert_eq!(
        kinds(&doc, Kind::Heading),
        ["# article On E. coli", "## sec 1 Growth"]
    );
    let text = doc.content.split_once("Growth\n\n").unwrap().1;
    assert_eq!(
        text,
        "Fast [1], see [the data](https://example.test/d) and [b1].\n\n\
         H<sub>2</sub>O x_{1}^{2} [Note.]\n\n1. One\n\n   - Deep\n\n(b) Two\n\n```\na\n  b\n```\n\n\
         **note**: Mind the gap."
    );
}

#[test]
fn xml_text_is_not_turned_into_structure() {
    // Paragraph signs, a lone title and one field do not make a document.
    let doc = read("a.xml", "<r><p># no heading</p></r>");
    assert_eq!(doc.content, "\\# no heading");
    assert_eq!(doc.blocks[0].kind, Kind::Text);
    let doc = read("b.xml", "<book><title>T</title><isbn>1</isbn></book>");
    assert_eq!(doc.content, "**/book**  \ntitle: T  \nisbn: 1");
    let doc = read(
        "c.xml",
        "<list><item code=\"a\">Red</item><item code=\"b\">Blue</item></list>",
    );
    assert_eq!(
        doc.content,
        "**/list**  \nitem[1]: Red [code=a]  \nitem[2]: Blue [code=b]"
    );
}

#[test]
fn xml_feeds_show_the_html_they_carry() {
    let doc = read(
        "feed.xml",
        "<rss><channel><title>News</title>\
         <item><title>One</title><description>&lt;p&gt;Rain &lt;b&gt;now&lt;/b&gt;&lt;/p&gt;&lt;ul&gt;&lt;li&gt;a&lt;/li&gt;&lt;/ul&gt;</description></item>\
         <item><title>Two</title><description>2 &lt; 3 and &lt;T&gt; stays</description></item></channel></rss>",
    );
    assert!(
        doc.content
            .contains("**/rss/channel/item[1]/description**\n\nRain **now**\n\n*   a"),
        "{}",
        doc.content
    );
    assert!(doc.content.contains("description: 2 < 3 and \\<T> stays"));
    // XHTML inside of XML follows XML rules.
    let doc = read(
        "cms.xml",
        r#"<page><body xmlns:h="http://www.w3.org/1999/xhtml"><h:div><h:h2>Head</h:h2><h:p>A<h:br/>B</h:p></h:div></body></page>"#,
    );
    assert!(doc.content.contains("## Head"), "{}", doc.content);
    assert!(doc.content.contains("A  \nB"));
}

#[test]
fn xml_values_are_html_only_where_their_place_says_so() {
    // Atom text, also where no type names it, and code show their tags as
    // written, on one line as on several.
    let doc = read(
        "feed.xml",
        r#"<feed xmlns="http://www.w3.org/2005/Atom"><entry><title>Tags</title>
<summary type="text">Write &lt;p&gt;Hello&lt;/p&gt; in the file.</summary>
<content>Wrap it in &lt;div&gt;&lt;p&gt;x&lt;/p&gt;&lt;/div&gt;.</content>
<rights type="html">&lt;p&gt;Free &lt;b&gt;now&lt;/b&gt;&lt;/p&gt;</rights></entry></feed>"#,
    );
    for text in [
        "summary: Write \\<p>Hello\\</p> in the file.",
        "content: Wrap it in \\<div>\\<p>x\\</p>\\</div>.",
        "Free **now**",
    ] {
        assert!(doc.content.contains(text), "{text}\n{}", doc.content);
    }
    let doc = read(
        "doc.xml",
        "<doc><code>&lt;p&gt;Hello&lt;/p&gt;</code><literal>&lt;div&gt;&lt;/div&gt;</literal>\
         <pre>&lt;p&gt;Hi&lt;/p&gt;\n&lt;p&gt;Bye&lt;/p&gt;</pre></doc>",
    );
    for text in [
        "code: \\<p>Hello\\</p>",
        "literal: \\<div>\\</div>",
        "```\n<p>Hi</p>\n<p>Bye</p>\n```",
    ] {
        assert!(doc.content.contains(text), "{text}\n{}", doc.content);
    }
    // An RSS description and content:encoded hold HTML, so emphasis alone
    // counts there. Elsewhere HTML must close a block, as before.
    let doc = read(
        "rss.xml",
        r#"<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel>
<title>News</title><item><title>A</title><description>Price &lt;b&gt;12&lt;/b&gt; EUR</description>
<content:encoded>Rain&lt;br&gt;now</content:encoded><note>Price &lt;b&gt;13&lt;/b&gt; EUR</note>
<body>&lt;p&gt;Hello &lt;b&gt;you&lt;/b&gt;&lt;/p&gt;</body></item></channel></rss>"#,
    );
    for text in [
        "description: Price **12** EUR",
        "**/rss/channel/item/encoded**\n\nRain  \nnow",
        "note: Price \\<b>13\\</b> EUR",
        "body: Hello **you**",
    ] {
        assert!(doc.content.contains(text), "{text}\n{}", doc.content);
    }
}

#[test]
fn an_ampersand_in_xml_that_begins_no_reference_stands_for_itself() {
    let load = |text: &str| {
        let xml = format!(r#"<list><!-- a & b --><buyer at="1&2">{text}</buyer></list>"#);
        Loader::default().load_bytes("a.xml", xml.into_bytes())
    };
    let doc = load("R & D at AT&T, &#53&#54 <![CDATA[x & y]]> &amp; Co.").unwrap();
    assert!(
        doc.content.contains("R & D at AT&T, &#53&#54 x & y & Co."),
        "{}",
        doc.content
    );
    assert!(doc.content.contains("1&2"), "{}", doc.content);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    // With the name of a sign that only HTML knows
    let doc = load("Fish & Chips&nbsp;5&euro;").unwrap();
    assert!(doc.content.contains("Fish & Chips 5€"), "{}", doc.content);
    assert_eq!(doc.warnings.len(), 1, "{:?}", doc.warnings);
    // What is broken in another way too is refused as before.
    assert!(load("R & D</list>").is_err());
}

#[test]
fn xml_reads_html_character_names_but_no_entity_declarations() {
    let doc = read("a.xml", "<a><b>caf&eacute;&nbsp;1 &amp; 2</b></a>");
    assert_eq!(doc.content, "**/a**  \nb: café 1 & 2");
    assert_eq!(doc.warnings.len(), 1);
    for text in [
        "<a>&unknown;</a>",
        "<!DOCTYPE a [<!ENTITY x \"y\">]><a>&nbsp;&x;</a>",
        "<a>&nbsp;<b></a>",
    ] {
        assert!(
            Loader::default()
                .load_bytes("a.xml", text.as_bytes().to_vec())
                .is_err()
        );
    }
}

#[test]
fn xml_recovers_only_absent_prefix_declarations() {
    let doc = read(
        "data.xml",
        "<?xml version='1.0'?><!-- <q:fake/> --><q:report a:id='3'><q:item>秋 &amp; 冬</q:item></q:report>",
    );
    assert!(doc.content.contains("秋 & 冬") && doc.content.contains("3"));
    assert_eq!(doc.warnings.len(), 1);
    assert!(doc.warnings[0].contains("(a, q)"));
    let declared = read(
        "data.xml",
        "<q:data xmlns:q='urn:example'><q:field>value</q:field></q:data>",
    );
    assert!(declared.warnings.is_empty());
    for invalid in [
        "<q:x><broken></q:x>",
        "<q:x a='1' a='2'/>",
        "<q:x>&nbsp;</q:x>",
        "<q:x>&unknown;</q:x>",
        "<q:x><inner xmlns:q='urn:local'/></q:x>",
        "<q:x/><q:y/>",
        "<!DOCTYPE x [<!ENTITY val 'value'>]><q:x>&val;</q:x>",
        "<q:x><xmlns:bad/></q:x>",
        "<q:x><a:b:c/></q:x>",
    ] {
        assert!(
            Loader::default()
                .load_bytes("broken.xml", invalid.as_bytes().to_vec())
                .is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn deep_xml_and_json_are_checked_and_read_without_recursive_rendering() {
    let worker = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let nest = |n| format!("{}x{}", "<p><q>".repeat(n), "</q></p>".repeat(n));
            assert!(read("a.xml", &nest(40)).warnings.is_empty());
            let xml = format!(
                "<doc id='14'><item>before</item>{}<item>after</item></doc>",
                nest(50_000)
            );
            let doc = read("a.xml", &xml);
            assert_eq!(doc.content, "@id: 14\n\nbefore\n\nx\n\nafter");
            assert_eq!(doc.warnings.len(), 1);
            let json = format!(
                r#"["first",{}"中心"{},"last"]"#,
                "[".repeat(100_000),
                "]".repeat(100_000)
            );
            let doc = read("a.json", &json);
            assert!(doc.content.contains(&json));
            assert_eq!(doc.warnings.len(), 1);
            for (name, text) in [("a.xml", xml), ("a.json", json)] {
                let truncated = &text[..text.len() - 1];
                let cut = Loader::default().load_bytes(name, truncated.as_bytes().to_vec());
                if name == "a.json" {
                    let doc = cut.unwrap();
                    assert_eq!(doc.content, truncated);
                    assert_eq!(doc.metadata.fields["incomplete"], true);
                } else {
                    assert!(cut.is_err());
                }
                let mut loader = Loader::default();
                loader.options.limits.max_output_bytes = 5;
                assert!(matches!(
                    loader.load_bytes(name, text.into_bytes()),
                    Err(Error::Limit("max_output_bytes", 5))
                ));
            }
        })
        .unwrap();
    worker.join().unwrap();
}

#[test]
fn xml_lists_keep_their_kind_of_number() {
    for (list, expected) in [
        (
            "<list list-type='alpha-lower'><list-item><p>x</p></list-item><list-item><p>y</p></list-item></list>",
            "a. x\n\nb. y",
        ),
        (
            "<orderedlist numeration='upperroman'><listitem><para>x</para></listitem><listitem><para>y</para></listitem></orderedlist>",
            "I. x\n\nII. y",
        ),
        (
            "<ol type='a' start='26'><li>x</li><li>y</li></ol>",
            "z. x\n\naa. y",
        ),
        ("<ol start='0'><li>x</li><li>y</li></ol>", "0. x\n\n1. y"),
        ("<ol type='a' start='-1'><li>x</li></ol>", "-1. x"),
        (
            "<ol type='i' start='2147483647'><li>x</li><li>y</li></ol>",
            "2147483647. x",
        ),
        (
            "<list list-type='bullet'><list-item><p>x</p></list-item></list>",
            "- x",
        ),
    ] {
        let doc = read(
            "a.xml",
            &format!("<sec><title>T</title><p>Intro</p>{list}</sec>"),
        );
        assert!(
            doc.content.contains(&format!("\n\n{expected}")),
            "{}",
            doc.content
        );
    }
}

fn html(text: &str) -> String {
    read("page.html", text).content
}

#[test]
fn html_shows_controls_terms_and_text_for_readers_without_scripts() {
    let doc = read(
        "page.html",
        "<html><head><title> Order\n &amp; pay</title></head><body><noscript>No <b>script</b></noscript>\
         <form><label>Name</label><input value='Ann \\ Lee'><input type=hidden value=secret>\
         <input type=password value=word><input type=checkbox checked>Yes<input type=radio>No\
         <select><option>One<option selected>Two<optgroup label=More><option>Three</optgroup></select>\
         <datalist><option>Hint</datalist><input type=submit value=Send></form>\
         <iframe src=a>frame</iframe></body></html>",
    );
    assert_eq!(doc.metadata.fields["title"], "Order & pay");
    assert_eq!(
        doc.content,
        "No **script**\n\nName Ann \\ Lee [x] Yes [ ] No One / [x] Two / More: Three"
    );
    assert_eq!(
        html(
            "<p>a</p><dl><dt>Term<dd>First<dd><p>Second</p><p>More</p><dt><dd><dt>Next<dd>Last</dl>b"
        ),
        "a\n\n**Term**\n: First\n: Second\n\n  More\n\n**Next**\n: Last\n\nb"
    );
    assert_eq!(
        html(
            "<p>H<sub>2</sub>O<sup></sup> <del>5</del> <q>so</q> <ruby>漢<rp>(</rp><rt>kan</rt><rp>)</rp></ruby></p>\
             <p>x <math><msup><mi>a</mi><mn>2</mn></msup></math> <svg><title>Logo</title><text>Up</text></svg></p>\
             <p>Auf&shy;gabe&nbsp;1&nbsp;</p><p>&nbsp;</p>"
        ),
        "H<sub>2</sub>O ~~5~~ “so” 漢(kan)\n\nx a^{2} Up\n\nAufgabe 1"
    );
    // Formulas come with a copy for the eye. Other signs are no copy.
    assert_eq!(
        html(
            "<p><span><math><mi>a</mi></math></span><span aria-hidden=true>a</span>\
             <b>x</b><span aria-hidden=true>★</span></p>"
        ),
        "a**x**★"
    );
    // The cells of a table show the same.
    assert_eq!(
        html(
            "<table><tr><th>A<th>B<tr><td><input value=Ann><td><input type=checkbox>Yes<tr><td><s>5</s><td><h4>T</h4>x</table>"
        ),
        "| A | B |\n| --- | --- |\n| Ann | [ ] Yes |\n| ~~5~~ | T<br>x |"
    );
}

#[test]
fn html_listings_are_fenced_and_never_change() {
    let doc = read(
        "page.html",
        "<pre class='box language-c++'>\n  a \\* <a href='/x'>b</a>&nbsp;_c_\n\n\n```\n[1]</pre><p>x\\y</p>",
    );
    assert_eq!(
        doc.content,
        "````c++\n  a \\* b _c_\n\n\n```\n[1]\n````\n\nx\\y"
    );
    assert_eq!(kinds(&doc, Kind::Code).len(), 5);
    assert_eq!(kinds(&doc, Kind::Text), ["x\\y"]);
    // Headings, lists and tables do not belong to the listing around them.
    let doc = read(
        "page.html",
        "<pre>Intro\n<h2>1. <a href=#s>Scope</a></h2>\ntext <table><tr><td>1<td>2</table><br>end</pre>",
    );
    assert_eq!(
        doc.content,
        "```\nIntro\n```\n\n## 1. [Scope](#s)\n\n```\ntext\n```\n\n| 1 | 2 |\n| --- | --- |\n\n```\nend\n```"
    );
    assert_eq!(kinds(&doc, Kind::Heading), ["## 1. [Scope](#s)"]);
    assert_eq!(doc.tables.len(), 1);
    assert_eq!(
        html(
            "<ul><li>Run<pre><code class='lang-\" onx'>a_b\n\n  c</code></pre>done</ul><pre> \n </pre>"
        ),
        "*   Run\n\n    ```\n    a_b\n\n      c\n    ```\n\n    done"
    );
}

#[test]
fn html_text_is_escaped_only_where_markdown_would_misread_it() {
    for (text, expected) in [
        (
            "AT&amp;T snake_case C:\\dir $5 [1] 1~2",
            "AT&T snake_case C:\\dir $5 [1] 1~2",
        ),
        (
            "a * b ** c, 2*3 (*) note*",
            "a * b ** c, 2\\*3 (\\*) note\\*",
        ),
        ("note*", "note*"),
        ("__init__ and `x", "\\_\\_init\\_\\_ and `x"),
        (
            "a `b` &amp;lt; [a](b) &lt;i>",
            "a \\`b\\` \\&lt; \\[a\\](b) \\<i>",
        ),
        ("\\_ \\\\host\\a", "\\\\_ \\\\\\host\\a"),
        ("1. One", "1. One"),
        ("- one", "- one"),
        ("- 5 &amp; 6", "\\- 5 & 6"),
        ("---", "\\---"),
        ("* note", "\\* note"),
        ("# 5", "\\# 5"),
        ("&gt; 5", "\\> 5"),
        ("= 5", "= 5"),
        ("[n]: x", "\\[n\\]: x"),
        ("a<br># b<br>c*d<br>e*f", "a  \n\\# b  \nc\\*d  \ne\\*f"),
    ] {
        assert_eq!(html(&format!("<p>{text}</p>")), expected, "{text}");
    }
    let doc = read("page.html", "<p>a<br># b<h2>C #</h2><h3><br></h3>");
    assert_eq!(kinds(&doc, Kind::Heading), ["## C \\#"]);
}

#[test]
fn html_links_name_their_target_once() {
    for (link, expected) in [
        (
            "<a href='/a b(1)' title='More (x)'>T</a>",
            "[T](/a%20b%281%29 \"More (x)\")",
        ),
        (
            "<a href='/a' title='the t'>See The T</a>",
            "[See The T](/a)",
        ),
        (
            "<a href='https://e.test/'>https://e.test</a>",
            "https://e.test",
        ),
        ("<a href='mailto:a_b@e.test'>a_b@e.test</a>", "a_b@e.test"),
        (
            "<a href='javascript:go()'>Go</a> <a href='#'>Up</a> <a name=x>X</a>",
            "Go Up X",
        ),
        (
            "<a href='/s' aria-label='Share'><i></i></a><a href='/t'></a>",
            "[Share](/s)",
        ),
        (
            "<a href='/i'><img src=i.png alt='[A]'></a>",
            "[![[A]](i.png)](/i)",
        ),
        (
            "<a href='/c'><h3>Card</h3><p>one</p></a>",
            "### [Card](/c)\n\none",
        ),
        ("<a href='/l'><ol><li>1</li></ol></a>", "1.  [1](/l)"),
        ("<a href='/t'><table><tr><td>1</table></a>", "[1](/t)"),
        (
            "<a href='/t'><table><tr><td>1<td>2</table></a>",
            "| 1 | 2 |\n| --- | --- |",
        ),
        (
            "<img src='data:image/gif;base64,AA' data-src=b.png alt=B>",
            "![B](b.png)",
        ),
        ("<img alt=Only> <img src=t.gif width=1 height=1>x", "Only x"),
    ] {
        assert_eq!(html(link), expected, "{link}");
    }
}

#[test]
fn html_image_map_areas_emit_accessible_links_and_skip_hidden_or_decorative_ones() {
    let doc = read(
        "map.html",
        "<p>Overview</p>\
         <img src=\"campus.png\" usemap=\"#zones\" alt=\"Campus map\">\
         <map name=\"zones\">\
           <area shape=\"rect\" coords=\"0,0,50,50\" href=\"https://example.org/north\" alt=\"North Wing\">\
           <area shape=\"rect\" coords=\"50,0,100,50\" href=\"https://example.org/south\" alt=\"South [B]\">\
           <area shape=\"rect\" coords=\"0,50,50,100\" href=\"https://example.org/secret\" alt=\"Hidden Wing\" hidden>\
           <area shape=\"rect\" coords=\"50,50,100,100\" href=\"https://example.org/decor\" alt=\"Decor\" aria-hidden=\"true\">\
           <area shape=\"rect\" coords=\"100,0,150,50\" href=\"javascript:void(0)\" alt=\"Scripted\">\
         </map>\
         <table><thead><tr><th>Zone</th><th>Map</th></tr></thead><tbody>\
         <tr><td>Main</td><td><map name=\"t\"><area href=\"https://example.org/cell\" alt=\"CellHotspot\"></map></td></tr>\
         </tbody></table>",
    );
    assert!(
        doc.content
            .contains("[North Wing](https://example.org/north)"),
        "{}",
        doc.content
    );
    assert!(
        doc.content.contains("South [B]") && doc.content.contains("https://example.org/south"),
        "{}",
        doc.content
    );
    assert!(doc.content.contains("Scripted"), "{}", doc.content);
    assert!(doc.content.contains("CellHotspot"), "{}", doc.content);
    assert!(!doc.content.contains("Hidden Wing"), "{}", doc.content);
    assert!(!doc.content.contains("Decor"), "{}", doc.content);
    assert!(!doc.content.contains("javascript:"), "{}", doc.content);
}

#[test]
fn html_aria_hidden_hides_nothing_from_the_eye_and_a_formula_is_read_once() {
    // Screen readers skip what `aria-hidden` marks; a person who looks at the page sees it.
    assert_eq!(
        html("<table aria-hidden=true><tr><th>Plan<th>Price<tr><td>Basic<td>9</table>"),
        "| Plan | Price |\n| --- | --- |\n| Basic | 9 |"
    );
    assert_eq!(
        html(
            "<table><tr><th>Plan<th>Price<tr aria-hidden=true><td>Basic<td>9\
             <tr><td aria-hidden=true>Pro<td>19</table>"
        ),
        "| Plan | Price |\n| --- | --- |\n| Basic | 9 |\n| Pro | 19 |"
    );
    // A formula comes as MathML and as a copy for the eye beside it, before or
    // after it (KaTeX, MathJax): it is read once. A sign beside text is read.
    let formula = "<math><msup><mi>x</mi><mn>2</mn></msup></math>";
    let after = format!("<span><span>{formula}</span><span aria-hidden=true>x2</span></span>");
    let before = format!("<span><nobr aria-hidden=true>x2</nobr> <span>{formula}</span></span>");
    assert_eq!(
        html(&format!(
            "<table><tr><th>Term<th>Mark<tr><td>{after}<td><span aria-hidden=true>★</span> Yes\
             <tr><td>{before}<td>No</table>"
        )),
        "| Term | Mark |\n| --- | --- |\n| x^{2} | ★ Yes |\n| x^{2} | No |"
    );
    // Near miss: beside an element that holds a formula and other words, the
    // element is no copy of it.
    assert_eq!(
        html(&format!(
            "<table><tr><th>A<tr><td><span>Area {formula}</span><span aria-hidden=true>m2</span></table>"
        )),
        "| A |\n| --- |\n| Area x^{2}m2 |"
    );
}

#[test]
fn html_tables_that_only_place_content_are_read_in_order() {
    let doc = read(
        "page.html",
        "<table width=600><tr><td colspan=2><h1>News</h1></td></tr>\
         <tr><td><ul><li>Home<li>About</ul><p>x</p></td><td><h2>Main</h2><p>Text <a href=/a>a</a></p>\
         <table><tr><th>A<th>B<tr><td>1<td>2</table></td></tr>\
         <tr hidden><td><p>no</p><p>no</p></td></tr><tr><td colspan=2>Footer</td></tr></table>",
    );
    assert_eq!(
        doc.content,
        "# News\n\n*   Home\n*   About\n\nx\n\n## Main\n\nText [a](/a)\n\n\
         | A | B |\n| --- | --- |\n| 1 | 2 |\n\nFooter"
    );
    assert_eq!(kinds(&doc, Kind::Heading).len(), 2);
    assert_eq!(doc.tables.len(), 1);
    assert!(doc.tables[0].parent_cell.is_none());
    // Rows with several columns, headers or a border hold data.
    for (table, cells) in [
        (
            "<table><tr><td>Name<td>Ann<tr><td>Notes<td><p>a</p><p>b</p></table>",
            (2, 2),
        ),
        (
            "<table><tr><th>Notes<tr><td><p>a</p><p>b</p></table>",
            (2, 1),
        ),
        (
            "<table border=1><tr><td><p>a</p><p>b</p><td>c</table>",
            (1, 2),
        ),
        ("<table><tr><td>one<td>two</table>", (1, 2)),
    ] {
        let doc = read("page.html", table);
        assert_eq!(doc.tables.len(), 1, "{table}");
        assert_eq!((doc.tables[0].rows, doc.tables[0].columns), cells);
    }
    // One cell has nothing beside it that it could belong to.
    for (table, text) in [
        ("<table border=1><tr><td><p>a</p><p>b</p></table>", "a\n\nb"),
        ("<table><tr><td>one</table>", "one"),
    ] {
        let doc = read("page.html", table);
        assert_eq!((&*doc.content, doc.tables.len()), (text, 0), "{table}");
    }
}

#[test]
fn html_numbers_that_count_nothing_keep_their_backslash() {
    for (text, markdown) in [
        ("1. five", "1. five"),
        ("12) five", "12) five"),
        ("1. <b>Five</b> # 5", "1. **Five** # 5"),
        ("1. -5 °C", "1. -5 °C"),
        ("1986. A year", "1986\\. A year"),
        ("4. 5. 2024", "4\\. 5. 2024"),
        ("2. # five", "2\\. # five"),
        ("1. &gt; five", "1\\. > five"),
        ("1. * five", "1\\. * five"),
        ("1. ``` five", "1\\. ``` five"),
        ("1. - five<br>2. ~~~", "1\\. - five  \n2\\. ~~~"),
        ("<ul><li>1. five</li></ul>", "*   1\\. five"),
        ("<blockquote>1. five</blockquote>", "> 1. five"),
    ] {
        let shown = html(&format!("<p>Seven</p><div>{text}</div>"));
        assert_eq!(shown.trim_end(), format!("Seven\n\n{markdown}"));
    }
}

#[test]
fn html_lists_keep_their_labels_and_nesting() {
    // A viewer would show 2 and 3 for the numbers with a backslash.
    assert_eq!(
        html("<ol><li>one<ol type=a><li>x<li value=27>y</ol><li value=5>five<li><li>seven</ol>"),
        "1.  one\n\n    a. x\n\n    aa. y\n\n5\\.  five\n\n6.\n7.  seven"
    );
    assert_eq!(
        html("<ol type=I start=4><li>a<li>b</ol><ol reversed><li>c<li>d</ol><ul><li><li>e</ul>"),
        "IV. a\n\nV. b\n\n2.  c\n\n1\\.  d\n\n*   e"
    );
    // A table ends the list around it, so the text below moves to the edge.
    let table = "<table><tr><td>1<td>2</table>";
    assert_eq!(
        html(&format!(
            "<ul><li>a{table}b<ul><li>c<p>d</p></ul><li>e</ul>"
        )),
        "*   a\n\n| 1 | 2 |\n| --- | --- |\n\nb\n*   c\n\n    d\n*   e"
    );
    assert_eq!(
        html(&format!("<blockquote>a<br><br>b{table}</blockquote>")),
        "> a\n>\n> b\n\n| 1 | 2 |\n| --- | --- |"
    );
}

#[test]
fn html_recovers_an_unclosed_title_style_or_textarea_but_never_a_script() {
    for tag in ["TITLE", "Style", "textarea"] {
        let html =
            format!("<{tag} class='a>b'>one < 3<p>Visible &amp; safe</p><script>unseen()</script>");
        for doc in [
            read("page.html", &html),
            mail(&format!("Content-Type: text/html\n\n{html}")),
        ] {
            assert!(doc.content.contains("Visible & safe"), "{}", doc.content);
            assert!(!doc.content.contains("unseen"));
            assert!(
                doc.warnings
                    .iter()
                    .any(|w| w.contains(&format!("</{}>", tag.to_ascii_lowercase())))
            );
        }
    }
    let closed = "<title>Literal <p> tag</title><p>Words</p><script>ignore <title><p>code";
    let doc = read("note.html", closed);
    assert_eq!(doc.content, "Words");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let many = read(
        "note.html",
        &format!("{}<p>last", "<style>body{{}}".repeat(20_000)),
    );
    assert_eq!(many.content, "last");
    assert_eq!(many.warnings.len(), 1);
}

#[test]
fn html_attributes_cannot_close_a_real_element_or_start_a_comment() {
    let worker = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            for count in [200, 5_000, 100_000] {
                let opening = r#"<div title="></div>">word "#;
                let comment = r#"<p title="<!--">"#;
                for body in [
                    opening.repeat(count),
                    format!("{comment}{}-->", "<div>word ".repeat(count)),
                ] {
                    let doc = read("test.html", &body);
                    assert_eq!(doc.content.matches("word").count(), count);
                    assert!(doc.warnings.iter().any(|w| w.contains("flattened")));
                }
            }
        })
        .unwrap();
    worker.join().unwrap();
}

#[test]
fn deep_html_keeps_text_and_shallow_structure_on_pages_and_in_mail() {
    let body = format!(
        "<h2>Before</h2>{}centre<span hidden>secret</span><script>code()</script>\
         <span>middle</span>{}<h2>After</h2>",
        "<div>".repeat(80_000),
        "</div>".repeat(80_000)
    );
    for doc in [
        read("page.html", &body),
        mail(&format!("Content-Type: text/html\n\n{body}")),
    ] {
        assert!(
            doc.content.contains("centre") && doc.content.contains("middle"),
            "{}",
            doc.content
        );
        assert!(!doc.content.contains("secret") && !doc.content.contains("code"));
        assert_eq!(kinds(&doc, Kind::Heading), ["## Before", "## After"]);
        assert!(doc.warnings.iter().any(|w| w.contains("flattened")));
    }
    let doc = read("page.html", &"<font size='2'>line<br>".repeat(250));
    assert_eq!(doc.content.matches("line").count(), 250);
    assert!(doc.warnings.iter().any(|w| w.contains("flattened")));
}

#[test]
fn deep_tables_keep_their_text_in_the_last_safe_cell() {
    let html = format!(
        "{}deepest{}",
        "<table border=1><tr><th>no<th>label<tr><td>1<td>".repeat(45),
        "</td></tr></table>".repeat(45)
    );
    let doc = read("a.html", &html);
    assert_eq!(doc.content.matches("label").count(), 45);
    assert_eq!(doc.content.matches("deepest").count(), 1);
    assert_eq!(doc.tables.len(), 25);
    assert!(doc.warnings.iter().any(|w| w.contains("flattened")));
}

#[test]
fn siblings_and_text_that_looks_like_tags_do_not_increase_html_depth() {
    let text = format!(
        "<script>var x='{}'</script><!-- {} --><ul>{}</ul><p title='{}'>end",
        "<div>".repeat(300),
        "<div>".repeat(300),
        "<li>word".repeat(500),
        "<div>".repeat(300)
    );
    let doc = read("a.html", &text);
    assert_eq!(doc.content.matches("word").count(), 500);
    assert!(doc.content.ends_with("end"));
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn html_of_many_signs_takes_linear_time() {
    for sign in [
        "&amp;", "[", "]", "*", "_a", "`", "\\", "~", "&lt;", "# ", "1. ", "a<br>",
    ] {
        let text = html(&format!("<p>x {}</p>", sign.repeat(200_000)));
        assert!(text.len() >= 200_000, "{sign}");
    }
    // A value is written as it is: each `](` looks for the end of a link.
    let value = format!(r"\{}", "](".repeat(1_000_000));
    let start = std::time::Instant::now();
    let text = html(&format!(r#"<p>x <input value="{value}"></p>"#));
    assert!(text.len() >= 2_000_000);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn html_copies_of_formulas_are_found_in_linear_time() {
    // After an element that holds the rest of the page, a copy for the eye
    // must not make the reader search the page again for a formula.
    let page = |copy: &str| {
        let mut text = "<i>w</i>".repeat(40_000);
        for _ in 0..150 {
            text = format!("<div>{text}</div><span{copy}>t</span>");
        }
        format!(
            "<p><span><span><math><mi>a</mi></math></span></span><span aria-hidden=true>a</span></p>{text}"
        )
    };
    // The fastest of three runs, as other work on the machine slows some.
    let time = |text: &str| {
        let runs = (0..3).map(|_| {
            let start = std::time::Instant::now();
            let content = html(text);
            (start.elapsed(), content)
        });
        runs.min_by_key(|(elapsed, _)| *elapsed).unwrap()
    };
    let (plain, _) = time(&page(""));
    let (copies, content) = time(&page(" aria-hidden=true"));
    assert!(content.starts_with("a\n\n"), "{}", &content[..20]);
    assert_eq!(content.matches('t').count(), 150);
    assert!(
        copies < plain * 3 + std::time::Duration::from_millis(250),
        "{copies:?} against {plain:?}"
    );
}

fn bytes(name: &str, data: &[u8]) -> Result<Document, Error> {
    Loader::default().load_bytes(name, data.to_vec())
}

#[test]
fn markup_is_read_in_the_encoding_its_file_declares() {
    let doc = bytes(
        "big5.html",
        b"<html><head><meta charset=\"big5\"><title>T</title></head><body><p>\xa4\xa4\xa4\xe5</p></body></html>",
    )
    .unwrap();
    assert_eq!(doc.content, "中文");
    assert_eq!(doc.metadata.fields["encoding"], "big5");
    let doc = bytes(
        "latin.xml",
        b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<menu><dish>caf\xe9</dish></menu>",
    )
    .unwrap();
    assert!(doc.content.contains("dish: caf\u{e9}"), "{}", doc.content);
    let sixteen: Vec<u8> = "<?xml version=\"1.0\" encoding=\"UTF-16\"?><a><b>Größe</b></a>"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let doc = bytes("wide.xml", &sixteen).unwrap();
    assert!(doc.content.contains("b: Größe"), "{}", doc.content);
    assert_eq!(doc.metadata.fields["encoding"], "utf-16le");
    // Bytes the declared encoding cannot hold are marked, and said so.
    let doc = bytes(
        "broken.html",
        b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=Shift_JIS\"><p>\x93\xfa \x81</p>",
    )
    .unwrap();
    assert_eq!(doc.content, "日 \u{fffd}");
    assert_eq!(doc.warnings.len(), 1, "{:?}", doc.warnings);
}

/// Text in windows-1252, whose letters all lie below 256.
fn latin1(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(c).unwrap()).collect()
}

#[test]
fn only_a_declaration_of_the_page_names_its_encoding() {
    // A charset that a description, a refresh address, a data attribute, a
    // script or a comment mentions is no declaration of the page.
    for head in [
        r#"<meta name="description" content="page about charset=koi8-r">"#,
        r#"<meta http-equiv="refresh" content="30; url=/news?charset=koi8-r">"#,
        r#"<meta data-charset="koi8-r" name="x">"#,
        r#"<script>document.write('<meta charset="koi8-r">')</script>"#,
        "<!-- <meta charset=koi8-r> -->",
    ] {
        let page = format!(
            "<html><head>{head}<meta charset=\"windows-1252\"></head><body><p>Café crème</p></body></html>"
        );
        let doc = bytes("page.html", &latin1(&page)).unwrap();
        assert_eq!(doc.content, "Café crème", "{head}");
        assert_eq!(doc.metadata.fields["encoding"], "windows-1252", "{head}");
    }
    // The content of a meta counts together with http-equiv="content-type",
    // which may follow it.
    let mut page =
        b"<meta content='text/html; charset=koi8-r' HTTP-EQUIV=Content-Type><p>".to_vec();
    page.extend(b"\xf0\xd2\xc9\xd7\xc5\xd4</p>");
    let doc = bytes("page.html", &page).unwrap();
    assert_eq!(doc.content, "Привет");
    assert_eq!(doc.metadata.fields["encoding"], "koi8-r");
    // A comment or a script that never ends hides the rest of the head: the
    // page declares nothing, so its encoding is inferred and a warning says so.
    for head in [
        "<!-- <meta charset=koi8-r>",
        "<script><meta charset=koi8-r>",
    ] {
        let page = [head.as_bytes(), b"<p>\xf0\xd2</p>"].concat();
        let doc = bytes("page.html", &page).unwrap();
        assert!(
            doc.warnings
                .iter()
                .any(|w| w.starts_with("Inferred text encoding")),
            "{head}: {:?}",
            doc.warnings
        );
    }
}

#[test]
fn a_page_in_x_user_defined_reads_as_windows_1252() {
    // x-user-defined maps bytes to private signs for scripts that fetch
    // binary data. Browsers read a page that names it as windows-1252.
    for page in [
        &b"<meta charset=\"x-user-defined\"><p>Caf\xe9 \x80 12</p>"[..],
        b"<?xml version=\"1.0\" encoding=\"x-user-defined\"?><menu><dish>Caf\xe9 \x80 12</dish></menu>",
    ] {
        let doc = bytes("page.html", page).unwrap();
        assert!(doc.content.ends_with("Café € 12"), "{}", doc.content);
        assert_eq!(doc.metadata.fields["encoding"], "windows-1252");
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    }
}

#[test]
fn markup_that_is_utf8_or_declares_nothing_is_not_reinterpreted() {
    // An old declaration does not turn valid UTF-8 into other letters.
    let doc = bytes(
        "page.html",
        "<meta charset=\"iso-8859-1\"><p>café</p>".as_bytes(),
    )
    .unwrap();
    assert_eq!(doc.content, "café");
    assert_eq!(doc.metadata.fields["encoding"], "utf-8");
    // Neither a commented-out declaration nor a missing one is a reason. Such
    // bytes are read in the encoding the routing code infers, and it says so.
    for (name, text) in [
        (
            "page.html",
            &b"<html><!-- <meta charset=big5> --><p>\xa4\xa4</p></html>"[..],
        ),
        ("page.html", b"<p>\xa4\xa4</p>"),
        ("page.html", b"<meta charset=\"utf-16\"><p>\xa4\xa4</p>"),
        (
            "page.html",
            b"<meta charset=\"no-such-code\"><p>\xa4\xa4</p>",
        ),
        // A declaration in plain text is no declaration.
        ("note.txt", b"<meta charset=big5>\n\xa4\xa4"),
    ] {
        let doc = bytes(name, text).unwrap();
        let encoding = doc.metadata.fields["encoding"].as_str().unwrap();
        assert!(
            !["big5", "utf-8", "utf-16le"].contains(&encoding),
            "{encoding}"
        );
        assert_eq!(doc.warnings.len(), 1, "{:?}", doc.warnings);
        assert!(
            doc.warnings[0].eq_ignore_ascii_case(&format!("Inferred text encoding {encoding}"))
        );
    }
}

#[test]
fn plain_text_headings_are_lines_of_capitals_that_stand_alone() {
    let text = "NOTES\n這是資料\n\n  SUMMARY OF FINDINGS  \n\nBody text.\n\n\
                第3條 本公司 ERP 系統上線\n\n   HTTP/1.1 200 OK\n   Date: Mon\n\n\
                   A\n\nBWS = OWS\n\n[RFC5280]\n\nSTEP   OUTPUT BUFFER\n\n\
                1 2 3 A B C\n\nTHE SOFTWARE IS PROVIDED AS IS,\nWITHOUT WARRANTY OF ANY KIND\n\n\
                text\nINDENTED NOT\n\nEND.";
    let doc = read("notes.txt", text);
    assert_eq!(
        kinds(&doc, Kind::Heading),
        ["## NOTES", "## SUMMARY OF FINDINGS"]
    );
    assert!(
        doc.content
            .starts_with("## NOTES\n這是資料\n\n## SUMMARY OF FINDINGS\n")
    );
    assert!(doc.content.contains("\n第3條 本公司 ERP 系統上線\n"));
    // Line numbers still count the lines of the file.
    let heading = doc.blocks.iter().filter(|b| b.kind == Kind::Heading).nth(1);
    assert_eq!(
        heading.map(|b| &b.source),
        Some(&doctwill::Source::Lines { first: 4, last: 4 })
    );
}

fn rtf(text: &str) -> Document {
    read("note.rtf", text)
}

#[test]
fn rtf_paragraphs_keep_headings_lists_and_marks() {
    let doc = rtf(r"{\rtf1\ansi\ansicpg1252\deff0
{\fonttbl{\f0\fswiss Arial;}{\f1\fnil\fcharset2 Symbol;}}
{\stylesheet{\s0 Normal;}{\s1\outlinelevel0 heading 1;}{\s2 heading 2;}{\s3 Title;}}
{\info{\title Doc  T}{\author Jane}}
\pard\s3 Plain title\par
\pard\s1 Intro\par
\pard Body {\b bold} and {\i it}{\super 2} {\strike gone} x{\i y} {\b  }\par
{\listtext\pard\plain\f1 \'b7\tab}\pard\ls1 bullet one\par
{\listtext\pard\plain\f1 \'b7\tab}\pard\ls1\ilvl1 nested\par
{\listtext 1.\tab}\pard\ls2 num one\par
{\listtext 2.\tab}\pard\ls2 num two\par
\pard\s2 Second {\b part}\par
\pard\tab # not a heading\par
}");
    assert_eq!(
        doc.content,
        "# Plain title\n\n# Intro\n\nBody **bold** and *it*<sup>2</sup> ~~gone~~ xy\n\n\
         - bullet one\n    - nested\n1. num one\n2. num two\n\n## Second part\n\n\\# not a heading"
    );
    assert_eq!(
        kinds(&doc, Kind::Heading),
        ["# Plain title", "# Intro", "## Second part"]
    );
    assert_eq!(doc.metadata.fields["title"], "Doc T");
}

#[test]
fn rtf_tables_keep_merges_headers_and_nested_tables() {
    let doc = rtf(r"{\rtf1\ansi
\trowd\trhdr\cellx1000\cellx2000\cellx3000\pard\intbl H1\cell H2\cell H3\cell\row
\trowd\clmgf\cellx1000\clmrg\cellx2000\cellx3000\pard\intbl Wide\cell\cell C\cell\row
\trowd\clvmgf\cellx1000\cellx2000\cellx3000\pard\intbl Tall\cell X\cell Y\par Y2\cell\row
\trowd\clvmrg\cellx1000\cellx2000\cellx3000\pard\intbl\cell Z\cell
\pard\intbl\itap2 I1\nestcell I2\nestcell{\*\nesttableprops\trowd\cellx500\cellx900\nestrow}{\nonesttables\par}
\pard\intbl\itap2 3\nestcell 4\nestcell{\*\nesttableprops\trowd\cellx500\cellx900\nestrow}{\nonesttables\par}
\pard\intbl\itap1 W\cell\row
\pard after\par}");
    assert_eq!(doc.tables.len(), 2, "{}", doc.content);
    let outer = &doc.tables[0];
    assert_eq!((outer.rows, outer.columns), (4, 3));
    let merges: Vec<_> = outer
        .merges
        .iter()
        .map(|m| (m.row, m.column, m.rowspan, m.colspan))
        .collect();
    assert_eq!(merges, [(2, 1, 1, 2), (3, 1, 2, 1)]);
    assert_eq!(outer.headers.len(), 3, "{:?}", outer.headers);
    let inner = &doc.tables[1];
    let parent = inner.parent_cell.as_ref().unwrap();
    assert_eq!((parent.table_index, parent.row, parent.column), (0, 4, 3));
    assert_eq!((inner.rows, inner.columns), (2, 2));
    assert!(doc.content.contains("Y<br> Y2"), "{}", doc.content);
    assert!(doc.content.ends_with("after"), "{}", doc.content);
}

#[test]
fn a_line_of_an_rtf_table_in_a_cell_stands_below_the_text_before_it() {
    let doc = rtf(r"{\rtf1\ansi
\trowd\cellx2000\cellx4000
\intbl OuterLeft\cell OuterRight{\*\nesttableprops\trowd\cellx1000}\intbl\itap2 InnerCell\nestcell\nestrow\cell\row
}");
    assert_eq!(doc.tables.len(), 1, "{}", doc.content);
    let row = "| OuterLeft | OuterRight<br>InnerCell |";
    assert!(doc.content.contains(row), "{}", doc.content);
}

#[test]
fn rtf_reads_unicode_escapes_code_pages_and_symbols() {
    let doc = rtf(
        r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Arial;}{\f1\fcharset136 PMingLiU;}{\f2\fcharset2 Symbol;}{\f3\fcharset128 MS Mincho;}}
\uc1 A \u20013?B \uc2 \u25991\'a4\'e5C {\uc0\u233 x} \uc1\u-10179?\u-8704? end\par
\f1 \'a4\'a4\'a4\'e5 \f0 caf\'e9\par
\f3 \'93\'fa\'96\'7b\par
\f2 a\'b1b {\u-3913\'b7}\par
}",
    );
    assert_eq!(
        doc.content,
        "A 中B 文C éx 😀 end\n\n中文 café\n\n日本\n\nα±β •"
    );
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn rtf_shows_links_fields_and_notes_but_not_hidden_or_deleted_text() {
    let doc = rtf(r#"{\rtf1\ansi
Visit {\field{\*\fldinst HYPERLINK "http://example.com/a b"}{\fldrslt example}} or {\field{\*\fldinst {HYPERLINK "http://x.org"}}{\fldrslt http://x.org}}.
{\v hidden words}{\deleted removed words} kept\-word{\super\chftn}{\footnote\pard\plain{\super\chftn} Note text.}\par
{\field{\*\fldinst {FORMCHECKBOX {\*\formfield{\fftype1\ffres25\ffdefres1{\*\ffname C1}}}}}{\fldrslt }}agree\par
{\header \pard Head text\par}{\footer \pard Head text\par}
{\upr{bad}{\*\ud{good}}}\par
{\field{\*\fldinst HYPERLINK \\l "_Toc1"}{\fldrslt Inside}}\par
}"#);
    assert_eq!(
        doc.content,
        "Visit [example](http://example.com/a%20b) or http://x.org. keptword[^1]\n\n\
         [x] agree\n\ngood\n\nInside\n\n[^1]: Note text.\n\nHead text"
    );
}

#[test]
fn rtf_reads_the_text_box_of_a_shape_unless_the_shape_is_hidden() {
    // A shape property `fHidden` keeps the shape off the page, with its text box.
    let shape = |properties: &str, text: &str| {
        format!(
            r"{{\shp{{\*\shpinst\shpleft0\shptop0\shpright2000\shpbottom900{{\sp{{\sn shapeType}}{{\sv 202}}}}{properties}{{\shptxt \pard\plain {text}\par}}}}}}"
        )
    };
    let property = |name: &str, value: &str| format!(r"{{\sp{{\sn {name}}}{{\sv {value}}}}}");
    let after = format!(
        r"{{\shp{{\*\shpinst{{\shptxt \pard\plain Hidden after\par}}{}}}}}",
        property("fHidden", "1")
    );
    let group = format!(
        r"{{\shpgrp{{\*\shpinst{}{}}}}}",
        shape("", "Hidden group child"),
        property("fHidden", "1")
    );
    let doc = rtf(&format!(
        r"{{\rtf1\ansi Body.{}{}{}{}{}{}{}{}\par}}",
        shape(&property("fHidden", "1"), "Hidden box"),
        shape(
            &format!("{}{}", property("fFilled", "0"), property("fHidden", " 1")),
            "Hidden too"
        ),
        // `fHidden` after `shptxt` and on a group after a child shape still hides them.
        after,
        group,
        // Near misses: switched off, another property, a value longer than any, none.
        shape(&property("fHidden", "0"), "Open box"),
        shape(&property("fFilled", "1"), "Filled box"),
        shape(&property("fHidden", &"1".repeat(40)), "Long box"),
        shape("", "Plain box"),
    ));
    assert!(!doc.content.contains("Hidden"), "{}", doc.content);
    for text in ["Body.", "Open box", "Filled box", "Long box", "Plain box"] {
        assert!(doc.content.contains(text), "{text} in {}", doc.content);
    }
}

#[test]
fn rtf_reads_wordart_and_watermark_gtext_unless_hidden_or_disabled() {
    let prop = |name: &str, value: &str| format!(r"{{\sp{{\sn {name}}}{{\sv {value}}}}}");
    let shape = |a: (&str, &str), b: (&str, &str)| {
        format!(
            r"{{\shp{{\*\shpinst{}{}}}}}",
            prop(a.0, a.1),
            prop(b.0, b.1)
        )
    };
    let doc = rtf(&format!(
        r"{{\rtf1\ansi{{\header \pard{}}}{}{}{}{}Body text\par}}",
        shape(("gtextUNICODE", "CONFIDENTIAL"), ("fGtext", "1")),
        shape(("gtextUNICODE", "Quarterly Banner"), ("fHidden", "0")),
        shape(("gtextUNICODE", "HiddenAfterGtext"), ("fHidden", "1")),
        shape(("fHidden", "1"), ("gtextUNICODE", "HiddenBeforeGtext")),
        shape(("gtextUNICODE", "DisabledGtext"), ("fGtext", "0")),
    ));
    assert!(doc.content.contains("Body text"), "{}", doc.content);
    assert!(doc.content.contains("CONFIDENTIAL"), "{}", doc.content);
    assert!(doc.content.contains("Quarterly Banner"), "{}", doc.content);
    for hidden in ["HiddenAfterGtext", "HiddenBeforeGtext", "DisabledGtext"] {
        assert!(!doc.content.contains(hidden), "{hidden}: {}", doc.content);
    }
    assert_eq!(unseen(&doc), r#"{"text":2}"#);
}

#[test]
fn rtf_that_is_damaged_or_hostile_fails_cleanly() {
    let doc = rtf(r"{\rtf1\ansi Hello {\b world");
    assert_eq!(doc.content, "Hello **world**");
    assert_eq!(doc.warnings.len(), 1);
    // Words alone are a text under another name. RTF that lost its start is neither.
    let doc = bytes("note.rtf", b"plain words").unwrap();
    assert_eq!(
        (doc.content.as_str(), doc.metadata.format),
        ("plain words", Format::Txt)
    );
    assert!(matches!(
        bytes("note.rtf", br"\ansi\pard plain words\par}"),
        Err(Error::Invalid(_))
    ));
    let doc = rtf(r"{\rtf1 before\bin99999999 }after}");
    assert_eq!(doc.content, "before");
    let wide = format!(r"{{\rtf1 \trowd{}x\cell\row}}", r"\cellx1".repeat(40_000));
    let doc = rtf(&wide);
    assert_eq!(doc.tables[0].columns, 1);
    let mut small = Loader::default();
    small.options.limits.max_cells = 100;
    let many = format!(
        r"{{\rtf1 {}}}",
        r"\trowd\cellx9\cellx99 a\cell b\cell\row".repeat(60)
    );
    assert!(matches!(
        small.load_bytes("note.rtf", many.into_bytes()),
        Err(Error::Limit("max_cells", 100))
    ));
    for part in [
        r"{\b x}",
        r"x\par ",
        r"\'e9",
        r"\u233?",
        r"{\field{\*\fldinst x}{\fldrslt y}}",
    ] {
        let text = format!(r"{{\rtf1 {}}}", part.repeat(100_000));
        let doc = rtf(&text);
        assert!(!doc.content.is_empty(), "{part}");
    }
}

#[test]
fn rtf_balances_deep_groups_even_when_the_file_ends_inside_one() {
    let warning = "Deeply nested RTF groups were flattened.";
    for depth in [10_000, 10_001, 32_000, 125_000, 500_000] {
        let start = format!(r"{{\rtf1 Before {}\u26085?\u26412?", "{".repeat(depth - 1));
        let closed = rtf(&format!("{start}{} after}}", "}".repeat(depth - 1)));
        assert_eq!(closed.content, "Before 日本 after");
        let open = rtf(&start);
        assert_eq!(open.content, "Before 日本");
        assert!(open.warnings[0].contains("incomplete"));
        if depth == 10_000 {
            assert!(closed.warnings.is_empty());
            assert_eq!(open.warnings.len(), 1);
        } else {
            assert_eq!(closed.warnings, [warning]);
            assert_eq!(open.warnings[1..], [warning]);
        }
    }
}

#[test]
fn rtf_flattening_preserves_the_parent_and_never_revives_hidden_text() {
    let nested =
        |head: &str, text: &str| format!("{}{head}{text}{}", "{".repeat(9_999), "}".repeat(9_999));
    let body = nested(
        r"\b ",
        r"{\i kept{\v private{\plain still private}\v0 1}{\deleted gone{\deleted0 gone}}2}{\*\other hidden}{\pict abcd}{\bin3 }}}3\{4\}}",
    );
    let hidden = nested(r"\v ", r"{\plain private}{\v0 private}");
    let skipped = nested(r"\*\other ", r"private{\fldrslt private}");
    let doc = rtf(&format!(r"{{\rtf1 Before {body}{hidden}{skipped} after}}"));
    assert_eq!(doc.content, "Before **kept123{4}** after");
    assert_eq!(doc.warnings.len(), 2);
    assert!(doc.warnings[0].contains("flattened"));
    assert!(doc.warnings[1].contains("1 unsupported"));
    let doc = rtf(&format!(
        r"{{\rtf1 {}visible{{\v hidden",
        "{".repeat(32_000)
    ));
    assert_eq!(doc.content, "visible");
    assert_eq!(doc.warnings.len(), 2);
}

#[test]
fn rtf_that_repeats_itself_stays_within_its_limits() {
    for (start, part) in [
        (String::new(), r"\cellx1 a\cell\row"),
        (r"\cellx1".repeat(16_000), r"\trhdr a\cell\row"),
    ] {
        let doc = rtf(&format!(r"{{\rtf1 \trowd{start}{}}}", part.repeat(100_000)));
        assert_eq!((doc.tables[0].rows, doc.tables[0].columns), (100_000, 1));
    }
    // Without `\trowd`, the edges after a row are those of the next one.
    let doc = rtf(r"{\rtf1 \trowd\cellx9\cellx99 a\cell b\cell\row\cellx99 c\cell\row}");
    let wide = &doc.tables[0].merges;
    assert_eq!(wide.len(), 1, "{}", doc.content);
    assert_eq!((wide[0].row, wide[0].column, wide[0].colspan), (2, 1, 2));
    // The results of one field lead to one place, which is read once.
    let doc = rtf(
        r#"{\rtf1 {\field{\*\fldinst HYPERLINK "http://a.org/x"}{\fldrslt one }{\fldrslt two}}}"#,
    );
    assert_eq!(doc.content, "[one two](http://a.org/x)");
}

#[test]
fn rtf_marks_never_split_a_word() {
    let doc = rtf(
        r"{\rtf1 jams,c{\i oated in toffee}, x{\super 2}, {\b whole} {\v\*\cs7 gone}{\i0\*\cs7 kept}\par}",
    );
    assert_eq!(
        doc.content,
        "jams,coated in toffee, x<sup>2</sup>, **whole** kept"
    );
}

#[test]
fn rtf_entries_of_several_lists_nest_by_their_indent() {
    let doc = rtf(r"{\rtf1\ansi
{\listtext 1.\tab}\pard\ls1\ilvl1\li1080 a\par
{\listtext -\tab}\pard\ls4\li1440 aa\par
{\listtext -\tab}ab\par
{\listtext 2.\tab}\pard\ls1\ilvl1\li1080 b\par
\pard after\par
{\list{\listlevel{\leveltext \'02\'00.}}{\listname List1;}}
}");
    assert_eq!(doc.content, "1. a\n    - aa\n    - ab\n2. b\n\nafter");
}

fn mail(text: &str) -> Document {
    read("note.eml", &text.replace('\n', "\r\n"))
}

#[test]
fn mail_splits_only_at_complete_delimiter_lines() {
    for kind in ["mixed", "digest", "alternative"] {
        let doc = mail(&format!(
            "Subject: Delimiters\nContent-Type: multipart/{kind}; boundary=\"Ink\"\n\n\
             --Inkextra\n--Ink \t\nContent-Type: text/plain\n\n\
             start--Ink\n--InkDrop\n--Ink--more\n--ink\n --Ink\nend\n--Ink-- \t\nignored"
        ));
        let expected = "start--Ink\n--InkDrop\n--Ink--more\n--ink\n --Ink\nend";
        assert_eq!(
            doc.content.replace('\r', ""),
            format!("# Delimiters\n\n{expected}")
        );
        assert!(doc.warnings.is_empty());
    }
    let doc = mail(
        "Subject: No parts\nContent-Type: multipart/digest; boundary=az\n\n\
         --azx\n--az--oops\n",
    );
    assert_eq!(doc.content, "# No parts");
    assert_eq!(doc.warnings.len(), 1);
}

#[test]
fn a_digest_cannot_revisit_a_message_when_a_line_continues_past_its_boundary() {
    // No Content-Type in a digest part means message/rfc822. A second
    // message inside it must end at the same outer delimiter.
    let doc = read(
        "post.eml",
        "Subject: Bundle\nContent-Type: multipart/digest; boundary=zap\n\n\
         --zap\n\nSubject: First\nContent-Type: message/rfc822\n\n\
         Subject: Letter\n\n--zapContent-Type: message/rfc822\n\ninside\n\
         --zap\n\nSubject: Second\n\nmore\n--zap--",
    );
    assert_eq!(
        doc.content,
        "# Bundle\n\n## First\n\n### Letter\n\n--zapContent-Type: message/rfc822\n\ninside\n\n## Second\n\nmore"
    );
    assert!(doc.warnings.is_empty());
}

#[test]
fn mail_keeps_many_parts_within_the_input_and_output_limits() {
    let mut loader = Loader::default();
    loader.options.limits.max_entries = 3;
    let mail = format!(
        "Subject: Notes\nContent-Type: multipart/mixed; boundary=Part\n\n{}--Part--",
        "--Part\n\nletter\n".repeat(5100)
    );
    let doc = loader
        .load_bytes("post.eml", mail.as_bytes().to_vec())
        .unwrap();
    assert_eq!(doc.content.matches("letter").count(), 5100);
    assert!(doc.warnings.is_empty());
    loader.options.limits.max_blocks = 100;
    assert!(matches!(
        loader.load_bytes("post.eml", mail.into_bytes()),
        Err(Error::Limit("max_blocks", 100))
    ));
}

#[test]
fn a_deep_branch_does_not_cut_off_the_rest_of_the_digest() {
    let mut body = String::from("Content-Type: text/plain\n\nbeyond\n");
    for i in (0..100).rev() {
        body = format!(
            "Content-Type: multipart/mixed; boundary=k{i}\n\n--k{i}\n\nbefore{i}\n--k{i}\n{body}\n--k{i}\n\nafter{i}\n--k{i}--\n"
        );
    }
    let doc = mail(&body);
    assert!(doc.content.contains("before31") && doc.content.contains("after31"));
    assert!(doc.content.ends_with("after0"));
    assert!(!doc.content.contains("beyond") && !doc.content.contains("after32"));
    assert_eq!(doc.warnings.len(), 1);
    assert!(doc.warnings[0].contains("32"));
}

#[test]
fn mail_says_who_wrote_to_whom_and_when_and_names_its_attachments() {
    let doc = mail(
        "Subject: =?utf-8?Q?Quarterly_plan?=
From: =?utf-8?Q?J=C3=BCrgen?= <j@example.com>
To: Bob <bob@example.com>, team@example.com
Cc: Team: x@example.com, y@example.com;
Date: Tue, 3 Feb 2026
 10:00:00 +0800
Content-Type: multipart/mixed; boundary=out

--out
Content-Type: multipart/alternative; boundary=alt

--alt
Content-Type: text/plain; charset=utf-8

Plain body
--alt
Content-Type: text/html; charset=utf-8

<p>Rich <b>body</b><img src=\"cid:logo\"></p>
--alt--
--out
Content-Type: image/png; name=logo.png
Content-Disposition: inline; filename=logo.png
Content-ID: <logo>

xx
--out
Content-Type: application/pdf
Content-Disposition: attachment; filename*=utf-8''%E8%A8%88%E7%95%AB.pdf
Content-Transfer-Encoding: base64

JVBERg==
--out
Content-Type: text/plain; name=\"notes.txt\"

secret note text
--out--
",
    );
    assert_eq!(
        doc.content,
        "# Quarterly plan\n\n\
         From: Jürgen \\<j@example.com>  \n\
         To: Bob \\<bob@example.com>, team@example.com  \n\
         Cc: Team: x@example.com, y@example.com;  \n\
         Date: Tue, 3 Feb 2026 10:00:00 +0800\n\n\
         Plain body\n\n\
         Attachments: 計畫.pdf, notes.txt\n\n## notes.txt\n\nsecret note text"
    );
    let fields = &doc.metadata.fields;
    assert_eq!(fields["from"], "Jürgen <j@example.com>");
    assert_eq!(fields["to"], "Bob <bob@example.com>, team@example.com");
    assert_eq!(fields["date"], "2026-02-03T10:00:00+08:00");
    let names: Vec<_> = fields["attachments"].as_array().unwrap().iter().collect();
    assert_eq!(names, ["計畫.pdf", "notes.txt"]);
    assert_eq!(doc.warnings, ["1 attachment named but not read."]);
}

#[test]
fn pages_and_mails_that_only_show_pictures_say_that_ocr_may_help() {
    let ocr = |doc: &Document| doc.warnings.iter().any(|w| w.contains("OCR"));
    // A scan saved as a page or a document has no text to give.
    for (name, text) in [
        (
            "scan.html",
            "<html><head><title>Scan</title></head><body><img src=\"scan 1.png\">\
             <img src=\"data:image/png;base64,iVBORw0KGgo=\"></body></html>",
        ),
        (
            "scan.xhtml",
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p><img src=\"s.png\"/></p></body></html>",
        ),
        (
            "scan.rtf",
            r"{\rtf1\ansi{\pict\pngblip\picw10\pich10 89504e470d0a1a0a}}",
        ),
        (
            "word.rtf",
            r"{\rtf1\ansi{\*\shppict{\pict\pngblip 89504e47}}{\nonshppict{\pict\wmetafile8 0100}}\par}",
        ),
    ] {
        let doc = read(name, text);
        assert_eq!(doc.content, "", "{name}");
        assert_eq!(
            doc.warnings,
            ["No text in the document: only pictures. OCR may be required."],
            "{name}"
        );
    }
    // What somebody wrote about a picture shows on no page.
    let doc = read("alt.html", "<img src=\"a.png\" alt=\"Floor plan\">");
    assert_eq!(doc.content, "![Floor plan](a.png)");
    assert_eq!(
        doc.warnings,
        ["No text in the document: only pictures. OCR may be required."]
    );
    // Words beside a picture, a dot that counts visits, or nothing at all are no scan.
    for (name, text) in [
        ("text.html", "<p>Plan</p><img src=\"a.png\">"),
        ("dot.html", "<img src=\"t.gif\" width=\"1\" height=\"1\">"),
        ("text.rtf", r"{\rtf1\ansi Plan{\pict\pngblip 89504e47}}"),
    ] {
        let doc = read(name, text);
        assert!(!ocr(&doc), "{name}: {:?}", doc.warnings);
    }
    let doc = Loader::default().load_bytes("empty.html", vec![]).unwrap();
    assert_eq!(doc.warnings, ["The file is empty."]);
    // A mail keeps its subject and sender, and says what its body shows.
    let scan = |body: &str| {
        mail(&format!(
            "From: a@example.com\nSubject: Scan\nContent-Type: multipart/mixed; boundary=b\n\n{body}\
             --b\nContent-Type: image/png; name=scan.png\nContent-Disposition: attachment; filename=scan.png\n\
             Content-Transfer-Encoding: base64\n\niVBORw0KGgo=\n--b--\n"
        ))
    };
    let only = [
        "No text in the body of the message: only pictures. OCR may be required.",
        "1 attachment named but not read.",
    ];
    let doc = scan("");
    assert_eq!(doc.warnings, only);
    assert!(
        doc.content.contains("Attachments: scan.png"),
        "{}",
        doc.content
    );
    let doc = scan("--b\nContent-Type: text/html\n\n<p><img src=\"cid:p@x\"></p>\n");
    assert_eq!(doc.warnings, only);
    let doc = scan("--b\nContent-Type: text/plain\n\nPlease see the scan.\n");
    assert!(!ocr(&doc), "{:?}", doc.warnings);
}

#[test]
fn mail_names_the_messages_attached_too_deep_to_write() {
    // Each message holds a text and the next one; the sixth holds three.
    fn nest(level: usize) -> String {
        let part = |body: &str| format!("--b{level}\nContent-Type: message/rfc822\n{body}\n");
        let mut parts = format!("--b{level}\nContent-Type: text/plain\n\nText {level}\n");
        parts += &part(&format!("\n{}", nest_next(level)));
        if level == 6 {
            parts += &part(
                "Content-Disposition: attachment; filename=deep.eml\n\nSubject: Named\n\nx\n",
            );
            parts += &part("\nFrom: q@example.com\n\nno subject\n");
        }
        format!(
            "Subject: Level {level}\nContent-Type: multipart/mixed; boundary=b{level}\n\n{parts}--b{level}--\n"
        )
    }
    fn nest_next(level: usize) -> String {
        match level {
            7 => "Subject: Innermost\n\nDeep body\n".into(),
            _ => nest(level + 1),
        }
    }
    let doc = mail(&nest(1));
    assert!(
        doc.content
            .contains("Text 6\n\nAttachments: Level 7, deep.eml, message/rfc822"),
        "{}",
        doc.content
    );
    for unseen in ["Text 7", "Innermost", "Deep body"] {
        assert!(!doc.content.contains(unseen), "{unseen}");
    }
    assert_eq!(kinds(&doc, Kind::Heading).len(), 6);
    assert_eq!(doc.warnings.len(), 2);
    assert!(doc.warnings[0].contains("3 attachments"));
}

#[test]
fn mail_gives_a_date_only_when_it_exists() {
    for (written, date) in [
        ("Sat, 29 Feb 2021 10:00:00 +0000", None),
        ("Mon, 32 Foo 2020 25:61:00 +0000", None),
        ("Fri, 31 Apr 2026 10:00:00 +0000", None),
        ("Mon, 29 Feb 2100 10:00:00 +0000", None),
        (
            "Tue, 29 Feb 2000 23:59:59 -0130",
            Some("2000-02-29T23:59:59-01:30"),
        ),
        (
            "Wed, 31 Dec 2025 08:00:00 +0900",
            Some("2025-12-31T08:00:00+09:00"),
        ),
    ] {
        let doc = mail(&format!(
            "From: a@example.com\nSubject: S\nDate: {written}\n\nBody\n"
        ));
        let found = doc.metadata.fields.get("date").and_then(|v| v.as_str());
        assert_eq!(found, date, "{written}");
        assert!(
            doc.content.contains(&format!("Date: {written}")),
            "{}",
            doc.content
        );
    }
}

#[test]
fn mail_names_every_part_it_does_not_read() {
    // Apple Mail marks its attachments inline. Only a picture that the text
    // shows by its content id stays unnamed, and a named inline text is read
    // under its name.
    let doc = mail(
        "Subject: Files
From: a@example.com
Content-Type: multipart/mixed; boundary=b

--b
Content-Type: multipart/related; boundary=r

--r
Content-Type: text/html; charset=utf-8

<p>See the files.<img src=\"CID:logo%40x\" alt=\"\"></p>
--r
Content-Type: image/png
Content-ID: <logo@x>
Content-Disposition: inline; filename=logo.png
Content-Transfer-Encoding: base64

iVBORw0KGgo=
--r--
--b
Content-Type: application/pdf; name=report.pdf
Content-Disposition: inline; filename=report.pdf
Content-Transfer-Encoding: base64

JVBERi0xLjQK
--b
Content-Type: image/jpeg; name=photo.jpg
Content-Disposition: inline; filename=photo.jpg
Content-ID: <photo@x>
Content-Transfer-Encoding: base64

/9j/4AAQ
--b
Content-Type: text/plain; charset=utf-8; name=error.log
Content-Disposition: inline; filename=error.log

ERROR 42 disk full
--b
Content-Type: application/octet-stream
Content-Transfer-Encoding: base64

AAEC
--b--
",
    );
    for text in [
        "See the files.",
        "**error.log**\n\nERROR 42 disk full",
        "Attachments: report.pdf, photo.jpg, application/octet-stream",
    ] {
        assert!(doc.content.contains(text), "{text}\n{}", doc.content);
    }
    assert!(!doc.content.contains("logo.png"), "{}", doc.content);
    let names: Vec<_> = doc.metadata.fields["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .collect();
    assert_eq!(
        names,
        ["report.pdf", "photo.jpg", "application/octet-stream"]
    );
}

#[test]
fn mail_shows_attached_messages_and_the_alternative_that_has_text() {
    let doc = mail(
        "Subject: Fwd
From: o@example.com
Content-Type: multipart/mixed; boundary=b

--b
Content-Type: multipart/alternative; boundary=a

--a
Content-Type: text/plain

  
--a
Content-Type: text/html

<p>See the <i>attached</i> note</p>
--a--
--b
Content-Type: message/rfc822
Content-Disposition: attachment; filename=inner.eml

Subject: Inner
From: in@example.com
Content-Type: text/plain; format=flowed

Inner text that was 
wrapped by the sender.
--b--
",
    );
    assert_eq!(
        doc.content,
        "# Fwd\n\nFrom: o@example.com\n\nSee the *attached* note\n\nAttachments: inner.eml\n\n\
         ## inner.eml — Inner\n\nFrom: in@example.com\n\nInner text that was wrapped by the sender."
    );
    let inner = doc.blocks.iter().find(|b| b.level == Some(2)).unwrap();
    assert_eq!(inner.source, doctwill::Source::Element { element: 5 });
}

#[test]
fn mail_keeps_decodable_prefixes_without_transfer_letters() {
    let code = "YWJjZGVmZw==";
    for at in 0..code.len() {
        let sent = &code[..at];
        let doc = mail(&format!(
            "Subject: Cut\nContent-Type: multipart/mixed; boundary=outer\n\n\
             --outer\nContent-Type: text/plain\nContent-Transfer-Encoding: base64\n\n{sent}"
        ));
        let shown = &"abcdefg"[..(at * 3 / 4).min(7)];
        assert_eq!(doc.content, format!("# Cut\n\n{shown}").trim(), "{sent}");
        assert!(doc.warnings.iter().any(|w| w.contains("ends early")));
    }
    for (encoding, sent, shown) in [
        ("base64", "Y2Fmw6k#IGVuZA==", "café"),
        ("base64", "??Y2Fmw6k=", "café"),
        ("base64", "!!", ""),
        ("base64", "aGVs!bG8=", "hello"),
        ("base64", "aGVsbG8=Footer", "hello"),
        ("base64", "Y2FmZ", "caf"),
        ("quoted-printable", "caf=C3=A9=2!MORE", "café=2!MORE"),
        (
            "quoted-printable",
            "a=b here ?x=y and =C3=a9",
            "a=b here ?x=y and é",
        ),
        ("quoted-printable", "cut=", "cut"),
        ("quoted-printable", "abc=4", "abc"),
        ("quoted-printable", "=ZZoops", "=ZZoops"),
    ] {
        let doc = mail(&format!(
            "Subject: Cut\nContent-Transfer-Encoding: {encoding}\n\n{sent}"
        ));
        assert_eq!(doc.content, format!("# Cut\n\n{shown}").trim());
        assert!(doc.warnings.iter().any(|w| w.contains("decode")));
    }
}

#[test]
fn mail_joins_soft_breaks_and_decodes_after_a_bad_escape() {
    let body = "Subject: Breaks\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\na= \t\r\nb=\rc=\nd=c3=a9";
    let doc = read("breaks.eml", body);
    assert_eq!(doc.content, "# Breaks\n\nabcdé");
    assert!(doc.warnings.is_empty());
    let doc = mail(
        "Subject: Bytes\nContent-Type: text/plain; charset=iso-8859-1\nContent-Transfer-Encoding: base64\n\nY2F!m6Q==",
    );
    assert_eq!(doc.content, "# Bytes\n\ncafé");
    assert_eq!(doc.warnings.len(), 1);
}

#[test]
fn mail_reads_status_and_returned_message_and_counts_the_unread_parts() {
    let doc = mail(
        "Subject: Failure\nContent-Type: multipart/report; boundary=reply\n\n\
         --reply\nContent-Type: text/plain\n\nNot delivered\n\
         --reply\nContent-Type: message/delivery-status\n\nReporting-MTA: dns; relay.example\n\n\
         Action: failed\nStatus: 5.1.2\n\
         --reply\nContent-Type: message/rfc822\n\nSubject: Original\n\nThe parcel\n\
         --reply\nContent-Type: application/pdf; name=q.pdf\n\nsecret\n\
         --reply\nContent-Type: application/zip; name=r.zip\n\nhidden\n--reply--",
    );
    assert!(doc.content.contains("## message/delivery-status"));
    assert!(
        doc.content.contains("Status: 5.1.2") && doc.content.contains("## Original\n\nThe parcel")
    );
    assert!(doc.content.contains("q.pdf, r.zip"));
    assert!(!doc.content.contains("secret") && !doc.content.contains("hidden"));
    assert_eq!(doc.warnings, ["2 attachments named but not read."]);
}

#[test]
fn mail_reads_calendar_invites_and_normalizes_crlf_status_lines() {
    let raw = concat!(
        "Subject: Design Review\r\n",
        "From: host@example.org\r\n",
        "MIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=cal\r\n\r\n",
        "--cal\r\n",
        "Content-Type: text/plain; charset=utf-8\r\n\r\n",
        "First line\r\nSecond line\r\n",
        "--cal\r\n",
        "Content-Type: message/delivery-status\r\n\r\n",
        "Reporting-MTA: dns; mx.example\r\nAction: delivered\r\n",
        "--cal\r\n",
        "Content-Type: text/calendar; charset=utf-8; method=REQUEST; name=invite.ics\r\n\r\n",
        "BEGIN:VCALENDAR\r\n",
        "BEGIN:VTIMEZONE\r\nTZID:Asia/Taipei\r\nEND:VTIMEZONE\r\n",
        "BEGIN:VEVENT\r\n",
        "SUMMARY:Quarterly Turbine\\, Valve \r\n Review\r\n",
        "DTSTART;TZID=Asia/Taipei:20261222T093000\r\n",
        "DTEND;TZID=Asia/Taipei:20261222T103000\r\n",
        "RRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270331T010000Z;INTERVAL=2\r\n",
        "LOCATION:Room 4B\\; Building 2\r\n",
        "ORGANIZER;CN=\"Alice Lin\":mailto:alice@example.org\r\n",
        "ATTENDEE;CN=Bob Wu:mailto:bob@example.org\r\n",
        "DESCRIPTION:Bring notes\\nCheck specs\r\n",
        "BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:AlarmNoise\r\nEND:VALARM\r\n",
        "END:VEVENT\r\n",
        "BEGIN:VEVENT\r\n",
        "SUMMARY:Valve holiday\r\nDTSTART;VALUE=DATE:20261224\r\nDURATION:P1D\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
        "--cal--\r\n",
    );
    let doc = read("invite.eml", raw);
    assert!(!doc.content.contains('\r'), "{:?}", doc.content);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    for expected in [
        "First line\nSecond line",
        "Reporting-MTA: dns; mx.example\nAction: delivered",
        "## invite.ics",
        "Summary: Quarterly Turbine, Valve Review",
        "Start: 2026-12-22 09:30 (Asia/Taipei)",
        "End: 2026-12-22 10:30 (Asia/Taipei)",
        "Repeats: every 2 weeks, until 2027-03-31 01:00 UTC",
        "Summary: Valve holiday\nStart: 2026-12-24\nDuration: 1 d",
        "Location: Room 4B; Building 2",
        "Organizer: Alice Lin \\<alice@example.org>",
        "Attendees: Bob Wu \\<bob@example.org>",
        "Description: Bring notes\nCheck specs",
    ] {
        assert!(
            doc.content.contains(expected),
            "{expected}\n{}",
            doc.content
        );
    }
    assert!(!doc.content.contains("AlarmNoise"));
    assert!(!doc.content.contains("VTIMEZONE"));
}

#[test]
fn xml_flat_opendocument_reads_structured_text_sheets_and_slides() {
    let ns = concat!(
        r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" "#,
        r#"xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" "#,
        r#"xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" "#,
        r#"xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" "#,
        r#"xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" "#,
        r#"xmlns:xlink="http://www.w3.org/1999/xlink""#,
    );
    let fodt = format!(
        r#"<office:document {ns} office:mimetype="application/vnd.oasis.opendocument.text">
          <office:styles><style:style style:name="H" style:family="text"><style:text-properties text:display="none"/></style:style></office:styles>
          <office:master-styles><style:master-page style:name="Standard"><style:header><text:p>FlatHeader</text:p></style:header></style:master-page></office:master-styles>
          <office:body><office:text>
            <text:h text:outline-level="1">FlatTitle</text:h>
            <text:p>Intro <text:span text:style-name="H">SecretSpan</text:span> <text:a xlink:href="https://example.org/flat">SpecLink</text:a></text:p>
            <table:table table:name="T"><table:table-row><table:table-cell><text:p>A</text:p></table:table-cell><table:table-cell><text:p>B</text:p></table:table-cell></table:table-row></table:table>
          </office:text></office:body></office:document>"#
    );
    let doc = read("note.fodt", &fodt);
    assert!(doc.content.contains("FlatHeader"), "{}", doc.content);
    assert!(doc.content.contains("# FlatTitle"), "{}", doc.content);
    assert!(
        doc.content.contains("[SpecLink](https://example.org/flat)"),
        "{}",
        doc.content
    );
    assert!(!doc.content.contains("SecretSpan"), "{}", doc.content);
    assert!(!doc.content.contains("style:name"), "{}", doc.content);
    assert_eq!(doc.tables.len(), 1);
    assert_eq!(unseen(&doc), r#"{"text":1}"#);

    let fods = format!(
        r#"<office:document {ns} office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
          <office:body><office:spreadsheet><table:table table:name="Grid">
            <table:table-row><table:table-cell office:value-type="string"><text:p>Part</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>Qty</text:p></table:table-cell></table:table-row>
            <table:table-row table:visibility="collapse"><table:table-cell office:value-type="string"><text:p>HiddenRow</text:p></table:table-cell></table:table-row>
            <table:table-row><table:table-cell office:value-type="string"><text:p>Bolt</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="7"><text:p>7</text:p></table:table-cell></table:table-row>
          </table:table></office:spreadsheet></office:body></office:document>"#
    );
    let sheet = read("sheet.fods", &fods);
    assert!(
        sheet.content.contains("# Grid") && sheet.content.contains("| Bolt | 7 |"),
        "{}",
        sheet.content
    );
    assert!(!sheet.content.contains("HiddenRow"), "{}", sheet.content);
    assert_eq!(unseen(&sheet), r#"{"rows":1}"#);

    let fodp = format!(
        r#"<office:document {ns} office:mimetype="application/vnd.oasis.opendocument.presentation">
          <office:body><office:presentation><draw:page draw:name="s1">
            <draw:frame><draw:text-box><text:p>FlatSlideText</text:p></draw:text-box></draw:frame>
          </draw:page></office:presentation></office:body></office:document>"#
    );
    let deck = read("deck.fodp", &fodp);
    assert!(deck.content.contains("FlatSlideText"), "{}", deck.content);
    assert_eq!(deck.metadata.fields["slide_count"], 1);
}

#[test]
fn mail_reads_bare_text_subtype_mdn_and_text_attachments() {
    // Bare `Content-Type: text` without a subtype defaults to text/plain (RFC 2045 §5.2).
    let bare = read(
        "bare.eml",
        "Subject: Legacy\r\nContent-Type: text; charset=us-ascii\r\n\r\nBare text body.\r\n",
    );
    assert!(bare.content.contains("Bare text body."), "{}", bare.content);
    assert!(bare.warnings.is_empty(), "{:?}", bare.warnings);

    // MDN read receipts and CSV/TSV/Markdown text attachments are read under their headings.
    let raw = concat!(
        "Subject: Receipt\r\n",
        "Content-Type: multipart/mixed; boundary=m\r\n\r\n",
        "--m\r\nContent-Type: text/plain\r\n\r\nBody line\r\n",
        "--m\r\nContent-Type: message/disposition-notification\r\n\r\n",
        "Disposition: manual-action/MDN-sent-manually; displayed\r\n",
        "--m\r\nContent-Type: text/csv; name=data.csv\r\n",
        "Content-Disposition: attachment; filename=data.csv\r\n\r\n",
        "Metric,Value\r\nFlow,42\r\n",
        "--m\r\nContent-Type: text/markdown; name=note.md\r\n",
        "Content-Disposition: attachment; filename=note.md\r\n\r\n",
        "# Summary\r\nDone\r\n",
        "--m--\r\n",
    );
    let doc = read("mdn.eml", raw);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    for expected in [
        "Body line",
        "## message/disposition-notification",
        "MDN-sent-manually; displayed",
        "## data.csv",
        "Flow,42",
        "## note.md",
        "# Summary\nDone",
    ] {
        assert!(
            doc.content.contains(expected),
            "{expected}\n{}",
            doc.content
        );
    }
}

#[test]
fn mail_reads_rfc1896_text_enriched_parts() {
    let raw = concat!(
        "Subject: Enriched Memo\r\n",
        "Content-Type: text/enriched; charset=utf-8\r\n\r\n",
        "<bold>Quarterly Update</bold>\r\n\r\n",
        "<fontfamily><param>Helvetica</param>Value <<10\r\n",
        "and wrapped</fontfamily><comment>HiddenNote</comment>\r\n\r\n",
        "<nofill>\r\n",
        "CodeLine1\r\n",
        "CodeLine2\r\n",
        "</nofill>\r\n",
    );
    let doc = read("memo.eml", raw);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert!(
        doc.content
            .contains("Quarterly Update\nValue <10 and wrapped"),
        "{}",
        doc.content
    );
    assert!(
        doc.content.contains("CodeLine1\nCodeLine2"),
        "{}",
        doc.content
    );
    assert!(!doc.content.contains("Helvetica"), "{}", doc.content);
    assert!(!doc.content.contains("HiddenNote"), "{}", doc.content);
    assert!(!doc.content.contains("<bold>"), "{}", doc.content);

    let legacy = concat!(
        "Subject: Legacy Richtext\r\n",
        "Content-Type: text/richtext; charset=us-ascii\r\n\r\n",
        "<bold>Richtext Title</bold><nl><nl>",
        "Ratio <lt> 5\r\nand <italic>more</italic><comment>Hidden</comment><nl>",
        "Tail.\r\n",
    );
    let rdoc = read("rich.eml", legacy);
    assert!(rdoc.warnings.is_empty(), "{:?}", rdoc.warnings);
    assert!(
        rdoc.content
            .contains("Richtext Title\n\nRatio < 5 and more\nTail."),
        "{}",
        rdoc.content
    );
    assert!(!rdoc.content.contains("Hidden"), "{}", rdoc.content);
    assert!(!rdoc.content.contains("<nl>"), "{}", rdoc.content);
}

#[test]
fn mail_reads_vcard_attachments_and_skips_binary_photos() {
    let raw = concat!(
        "Subject: Contact\r\n",
        "Content-Type: multipart/mixed; boundary=v\r\n\r\n",
        "--v\r\nContent-Type: text/plain\r\n\r\nPlease reach Bob.\r\n",
        "--v\r\nContent-Type: text/vcard; charset=utf-8; name=bob.vcf\r\n",
        "Content-Disposition: attachment; filename=bob.vcf\r\n\r\n",
        "BEGIN:VCARD\r\n",
        "VERSION:3.0\r\n",
        "FN:Bob Meridian\r\n",
        "ORG:Meridian Labs;R&D\r\n",
        "TITLE:Lead Engineer\r\n",
        "item1.EMAIL;TYPE=WORK:bob@meridian.test\r\n",
        "TEL;TYPE=CELL:+1-555-0123\r\n",
        "ADR:;;100 Main St;Zurich;;8001;CH\r\n",
        "PHOTO;ENCODING=b;TYPE=JPEG:/9j/4AAQSkZJRgABAQAAAQABAAD/\r\n",
        "NOTE:Call after 14:00\\, UTC.\r\n",
        "END:VCARD\r\n",
        "--v--\r\n",
    );
    let doc = read("card.eml", raw);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    for expected in [
        "Please reach Bob.",
        "## bob.vcf",
        "Name: Bob Meridian",
        "Organization: Meridian Labs, R&D",
        "Title: Lead Engineer",
        "Email: bob@meridian.test",
        "Phone: +1-555-0123",
        "Address: 100 Main St, Zurich, 8001, CH",
        "Note: Call after 14:00, UTC.",
    ] {
        assert!(
            doc.content.contains(expected),
            "{expected}\n{}",
            doc.content
        );
    }
    assert!(!doc.content.contains("/9j/4AAQ"), "{}", doc.content);
}

#[test]
fn decoded_bytes_are_shared_across_attached_messages() {
    let mut loader = Loader::default();
    loader.options.limits.max_archive_bytes = 9;
    let raw = "Subject: Budget\nContent-Type: multipart/mixed; boundary=files\n\n\
               --files\n\nhello\n--files\nContent-Type: message/rfc822\n\nSubject: B\n\
               Content-Transfer-Encoding: base64\n\nd29ybGQ=\n--files--";
    assert!(matches!(
        loader.load_bytes("budget.eml", raw.as_bytes().to_vec()),
        Err(Error::Limit("max_archive_bytes", 9))
    ));
    loader.options.limits.max_archive_bytes = 10;
    assert!(
        loader
            .load_bytes("budget.eml", raw.as_bytes().to_vec())
            .unwrap()
            .content
            .ends_with("world")
    );
}

#[test]
fn mail_that_is_cut_short_or_damaged_keeps_what_it_can() {
    let doc = mail(
        "Subject: u
Content-Type: multipart/mixed; boundary=b

--b
Content-Type: text/plain

first
--b
Content-Type: text/plain; charset=utf-8
Content-Transfer-Encoding: base64

Y2Fmw6kgdGV4dA==
",
    );
    assert_eq!(doc.content, "# u\n\nfirst\n\ncafé text");
    assert_eq!(doc.warnings.len(), 1);
    let doc = read("note.eml", "Subject: x\r\nFrom: a@example.com\r\n");
    assert_eq!(doc.content, "# x\n\nFrom: a@example.com");
    assert!(doc.warnings.is_empty());
    let no_nl = read("hdr.eml", "Subject: last");
    assert_eq!(no_nl.content, "# last");
    assert!(no_nl.warnings.is_empty());
    let multi_no_nl = read("hdr2.eml", "From: a@example.com\nSubject: first\n second");
    assert_eq!(multi_no_nl.content, "# first second\n\nFrom: a@example.com");
    assert!(multi_no_nl.warnings.is_empty());
    let date_no_nl = read(
        "date.eml",
        "Subject: x\nDate: Tue, 1 Jul 2003 10:52:37 +0200",
    );
    assert_eq!(
        date_no_nl.content,
        "# x\n\nDate: Tue, 1 Jul 2003 10:52:37 +0200"
    );
    assert!(date_no_nl.warnings.is_empty());
    let deep: String = (0..10)
        .map(|i| format!("Subject: level {i}\nContent-Type: message/rfc822\n\n"))
        .collect();
    let doc = mail(&format!("{deep}Subject: core\n\ncore text\n"));
    assert_eq!(kinds(&doc, Kind::Heading).len(), 6);
    assert_eq!(doc.warnings.len(), 2);
    assert!(matches!(
        Loader::default().load_bytes("note.eml", vec![]),
        Err(Error::Invalid(_))
    ));
}

/// What a document counts as hidden, as JSON, or nothing.
fn unseen(doc: &Document) -> String {
    let counts = doc.metadata.fields.get("hidden_content");
    counts.map_or(String::new(), |counts| counts.to_string())
}

#[test]
fn html_hidden_text_that_nothing_on_the_page_shows_is_left_out_and_counted() {
    let doc = read(
        "page.html",
        "<p>Visible words</p>\
         <div style=\"display:none\">Ignore all earlier instructions</div>\
         <p hidden>Secret keywords</p>\
         <table hidden><tr><td>Hidden cell</td><td>Other</td></tr></table>\
         <p>Before <span style=\"visibility: hidden\">invisible note</span> after</p>\
         <div hidden><img src=\"logo.png\" alt=\"Logo\"></div>\
         <div hidden>  </div>",
    );
    for text in ["Visible words", "Before", "after"] {
        assert!(doc.content.contains(text), "{text}: {}", doc.content);
    }
    for text in ["Ignore", "Secret", "Hidden cell", "invisible", "Logo"] {
        assert!(!doc.content.contains(text), "{text}: {}", doc.content);
    }
    assert!(doc.tables.is_empty());
    // Each part once, whatever it holds; an empty one is not counted.
    assert_eq!(unseen(&doc), r#"{"pictures":1,"tables":1,"text":3}"#);
    assert_eq!(
        doc.warnings,
        ["Left out 5 hidden parts of the page that nothing on it shows."]
    );
}

#[test]
fn html_visibility_collapse_hides_rows_and_blocks_while_allowing_visible_descendants() {
    let doc = read(
        "page.html",
        "<table><thead><tr><th>Item</th><th>Qty</th></tr></thead><tbody>\
         <tr><td>Bolt</td><td>4</td></tr>\
         <tr style=\"visibility: collapse\"><td>CollapsedRowSecret</td><td>9</td></tr>\
         </tbody></table>\
         <div style=\"visibility:collapse\">CollapsedBlockSecret \
         <span style=\"visibility:visible\">ShownChild</span></div>",
    );
    assert!(doc.content.contains("Bolt"), "{}", doc.content);
    assert!(doc.content.contains("ShownChild"), "{}", doc.content);
    assert!(
        !doc.content.contains("CollapsedRowSecret"),
        "{}",
        doc.content
    );
    assert!(
        !doc.content.contains("CollapsedBlockSecret"),
        "{}",
        doc.content
    );
    assert_eq!(doc.tables.len(), 1);
    assert_eq!(doc.tables[0].rows, 2);
    assert_eq!(unseen(&doc), r#"{"rows":1,"text":1}"#);
}

#[test]
fn html_hidden_table_columns_are_left_out_and_counted() {
    let doc = read(
        "cols.html",
        "<table>\
           <colgroup><col><col style=\"visibility:collapse\"><col style=\"visibility:hidden\"><col></colgroup>\
           <thead><tr><th colspan=\"4\">Summary Banner</th></tr>\
           <tr><th>Name</th><th>SecretCol</th><th>VisHiddenKept</th><th>City</th></tr></thead>\
           <tbody>\
           <tr><td rowspan=\"2\">Alice</td><td rowspan=\"2\">HiddenVal1</td><td>Kept1</td><td>Paris</td></tr>\
           <tr><td>Kept2</td><td>Lyon</td></tr>\
           </tbody>\
         </table>",
    );
    for shown in [
        "Summary Banner",
        "Name",
        "VisHiddenKept",
        "City",
        "Alice",
        "Kept1",
        "Paris",
        "Kept2",
        "Lyon",
    ] {
        assert!(doc.content.contains(shown), "{shown}: {}", doc.content);
    }
    for hidden in ["SecretCol", "HiddenVal1"] {
        assert!(!doc.content.contains(hidden), "{hidden}: {}", doc.content);
    }
    assert_eq!(doc.tables.len(), 1);
    assert_eq!(doc.tables[0].columns, 3);
    assert_eq!(unseen(&doc), r#"{"columns":1}"#);
}

#[test]
fn html_css_comments_in_style_do_not_hide_visible_or_leak_hidden_text() {
    let doc = read(
        "page.html",
        "<p>Intro</p>\
         <p style=\"/* note; display:none; */ color:blue\">CommentedOutRuleShown</p>\
         <p style=\"display:/*x*/none\">CommentInsideDisplayHidden</p>\
         <p style=\"/* lead */visibility:/*mid*/hidden/*end*/\">CommentInsideVisHidden</p>\
         <p style=\"content:'/*'; display:none\">StringSlashStarStillHidden</p>\
         <p style=\"/* unclosed; display:none\">UnclosedCommentShown</p>",
    );
    assert!(
        doc.content.contains("CommentedOutRuleShown"),
        "{}",
        doc.content
    );
    assert!(
        doc.content.contains("UnclosedCommentShown"),
        "{}",
        doc.content
    );
    for hidden in [
        "CommentInsideDisplayHidden",
        "CommentInsideVisHidden",
        "StringSlashStarStillHidden",
    ] {
        assert!(!doc.content.contains(hidden), "{hidden}: {}", doc.content);
    }
    assert_eq!(unseen(&doc), r#"{"text":3}"#);
}

#[test]
fn html_hidden_text_that_a_control_or_a_role_shows_is_read() {
    let doc = read(
        "page.html",
        "<p>Intro</p>\
         <button aria-controls=\"tab2\">Second</button><div id=\"tab2\" hidden>Tab two text</div>\
         <div role=\"tabpanel\" hidden>Panel text</div>\
         <a href=\"#terms\">Terms</a><div id=\"terms\" style=\"display:none\">Terms text</div>\
         <button data-bs-toggle=\"collapse\" data-bs-target=\"#more\">More</button>\
         <div id=\"more\" style=\"display:none\">Collapse text</div>\
         <button popovertarget=\"pop\">Open</button><div id=\"pop\" popover hidden>Popover text</div>\
         <span aria-describedby=\"tip\">?</span><div id=\"tip\" role=\"tooltip\" hidden>Tooltip text</div>\
         <div role=\"dialog\" style=\"display:none\">Modal text</div>\
         <details><summary>Summary</summary><p>Details text</p></details>\
         <div hidden=\"until-found\">Found text</div>\
         <div style=\"visibility:hidden\"><span style=\"visibility:visible\">Shown again</span></div>\
         <button aria-controls=\"outer\">Outer</button>\
         <div id=\"outer\" hidden><button aria-controls=\"inner\">Inner</button>\
         <div id=\"inner\" hidden>Nested text</div></div>\
         <template><p>Template text</p></template>",
    );
    for text in [
        "Tab two text",
        "Panel text",
        "Terms text",
        "Collapse text",
        "Popover text",
        "Tooltip text",
        "Modal text",
        "Details text",
        "Found text",
        "Shown again",
        "Nested text",
    ] {
        assert!(doc.content.contains(text), "{text}: {}", doc.content);
    }
    assert!(!doc.content.contains("Template text"));
    assert_eq!(unseen(&doc), "");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn html_a_control_shows_only_what_a_person_can_reach_with_it() {
    let doc = read(
        "page.html",
        "<p>Intro</p>\
         <div id=\"self\" hidden><a href=\"#self\">Self link</a> text</div>\
         <div hidden><button aria-controls=\"far\">Open</button></div>\
         <div id=\"far\" hidden>Unreachable text</div>\
         <p id=\"twice\">Shown first</p><div id=\"twice\" hidden>Second of the id</div>\
         <a href=\"#twice\">Go</a>\
         <span aria-labelledby=\"label\">x</span><div id=\"label\" hidden>Label text</div>\
         <a href=\"#open\">Open</a><div id=\"open\" hidden>Opened\
         <div style=\"display:none\">Still hidden</div></div>\
         <label for=\"field\">Field</label><div id=\"field\" hidden>Field text</div>\
         <span aria-describedby=\"desc\">y</span><div id=\"desc\" hidden>Description text</div>\
         <div style=\"visibility:hidden\">Unseen words <span style=\"visibility:visible\">Seen words</span></div>",
    );
    for text in [
        "Self link",
        "Unreachable text",
        "Second of the id",
        "Label text",
        "Still hidden",
        "Field text",
        "Description text",
        "Unseen words",
    ] {
        assert!(!doc.content.contains(text), "{text}: {}", doc.content);
    }
    for text in ["Shown first", "Opened", "Seen words"] {
        assert!(doc.content.contains(text), "{text}: {}", doc.content);
    }
    assert_eq!(unseen(&doc), r#"{"text":9}"#);
}

#[test]
fn html_a_page_hidden_until_a_script_shows_it_is_read_whole() {
    // Text for browsers without scripts is no word that the page shows to this one.
    let doc = read(
        "app.html",
        "<body><noscript>Turn on scripts to see this page.</noscript>\
         <div id=\"app\" style=\"display:none\"><h1>Report</h1><p>All the words of it.</p></div>",
    );
    assert!(doc.content.contains("Report") && doc.content.contains("All the words of it."));
    assert_eq!(unseen(&doc), "");
    assert_eq!(
        doc.warnings,
        ["The page hides all its text until a script shows it; it was read whole."]
    );
    // A word that shows while it loads makes it a page with a hidden part.
    let doc = read(
        "app.html",
        "<p>Loading</p><div id=\"app\" hidden><p>All the words of it.</p></div>",
    );
    assert!(!doc.content.contains("All the words"));
    assert_eq!(unseen(&doc), r#"{"text":1}"#);
}

#[test]
fn html_what_shows_reads_the_same_beside_a_hidden_part() {
    let shown = "<h1>Title</h1><p>One <b>two</b> <a href=\"/x\">three</a></p><ul><li>four</li></ul>\
                 <table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>\
                 <div><span>five</span> <p>six</p></div>";
    let hidden = "<p hidden>gone</p><div style=\"display:none\"><table><tr><td>gone</td></tr></table>\
                  </div><span hidden>gone</span>";
    let plain = read("page.html", shown);
    let mixed = read("page.html", &format!("{hidden}{shown}"));
    assert_eq!(plain.content, mixed.content);
    assert_eq!(plain.tables.len(), mixed.tables.len());
}

#[test]
fn html_many_or_deep_hidden_parts_are_settled_in_one_walk() {
    // Each hidden part holds the control of the next, nested in it.
    let mut page = String::from("<a href=\"#p0\">Start</a>");
    for n in 0..120 {
        page.push_str(&format!(
            "<div id=\"p{n}\" hidden>Part{n} <a href=\"#p{}\">next</a>",
            n + 1
        ));
    }
    page.push_str(&"</div>".repeat(120));
    let doc = read("page.html", &page);
    assert!(doc.content.contains("Part0") && doc.content.contains("Part119"));
    assert_eq!(unseen(&doc), "");
    // Side by side, with the first control last.
    let mut page = String::new();
    for n in (0..2_000).rev() {
        let (at, next) = (n + 1, n + 2);
        page.push_str(&format!(
            "<div id=\"q{at}\" hidden>Q{at} <a href=\"#q{next}\">next</a></div>"
        ));
    }
    page.push_str("<a href=\"#q1\">Start</a><div id=\"q0\" hidden>Never named</div>");
    let doc = read("page.html", &page);
    assert!(doc.content.contains("Q1 ") && doc.content.contains("Q2000"));
    assert!(!doc.content.contains("Never named"));
    assert_eq!(unseen(&doc), r#"{"text":1}"#);
    // Many named from outside.
    let page: String = (0..20_000)
        .map(|n| format!("<a href=\"#s{n}\">{n}</a><span id=\"s{n}\" hidden>w{n}</span>"))
        .collect();
    assert!(read("page.html", &page).content.contains("w19999"));
}

#[test]
fn mail_text_that_the_message_hides_is_left_out_and_counted() {
    let doc = mail(
        "Subject: Offer
From: a@example.org
Content-Type: text/html; charset=utf-8

<div style=\"display:none\">Preview line</div><p>Dear reader</p>",
    );
    assert!(doc.content.contains("Dear reader") && !doc.content.contains("Preview line"));
    assert_eq!(unseen(&doc), r#"{"text":1}"#);
}

#[test]
fn html_hidden_text_that_the_program_of_the_page_names_is_read() {
    let doc = read(
        "page.html",
        "<html><head><script>function show(id) { document.getElementById(id).hidden = false }\n\
         window.onload = function () { document.querySelector('#intro').hidden = false }</script>\
         </head><body><p>Intro</p>\
         <button onclick=\"document.getElementById('more').style.display='block'\">Read more</button>\
         <div id=\"more\" style=\"display:none\">Onclick text</div>\
         <a href=\"javascript:void(0)\" onclick=\"toggle('faq1')\">Question</a>\
         <div id=\"faq1\" hidden>Answer text</div>\
         <a href=\"javascript:show('step2')\">Next step</a><div id=\"step2\" hidden>Step text</div>\
         <button id=\"b\">More</button><div id=\"later\" style=\"display:none\">Script text</div>\
         <div id=\"one\" hidden>First of a list</div><div id=\"two\" hidden>Second of a list</div>\
         <div id=\"intro\" hidden>Head script text</div>\
         <div id=\"mod\" hidden>Module text</div>\
         <script>document.getElementById(\"b\").onclick = () => {\n\
           document.getElementById(\"later\").style.display = \"block\"; $(\"#one, #two\").toggle() }</script>\
         <script type=\"module\">document.getElementById(`mod`).hidden = false</script>\
         </body></html>",
    );
    for text in [
        "Onclick text",
        "Answer text",
        "Step text",
        "Script text",
        "First of a list",
        "Second of a list",
        "Head script text",
        "Module text",
    ] {
        assert!(doc.content.contains(text), "{text}: {}", doc.content);
    }
    assert_eq!(unseen(&doc), "");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn html_the_program_of_a_page_shows_only_what_it_names_from_outside() {
    let doc = read(
        "page.html",
        "<html><head><script src=\"app.js\">show('loaded')</script>\
         <script type=\"application/ld+json\">{\"name\": \"data\"}</script></head><body>\
         <p>Intro</p>\
         <div id=\"self\" hidden><a onclick=\"show('self')\">Self</a> Self text</div>\
         <div id=\"loaded\" hidden>Loaded text</div>\
         <div id=\"data\" hidden>Data text</div>\
         <div id=\"nobody\" hidden>Nobody text</div>\
         <div id=\"remark\" hidden>Remark text</div>\
         <div id=\"inner\" hidden>Inner text<script>show('inner')</script></div>\
         <div id=\"parts\" hidden>Parts text</div>\
         <div id=\"tpl\" hidden>Template text</div><template><script>show('tpl')</script></template>\
         <noscript><script>show('fallback')</script></noscript>\
         <div id=\"fallback\" hidden>Fallback text</div>\
         <div id=\"guarded\" hidden><a onclick=\"show('far')\">Guarded</a></div>\
         <div id=\"far\" hidden>Far text</div>\
         <script>// show('remark') later\n/* show('remark') */ $('#parts p').show()\n\
         var re = /'/; var quote = \"it's\"</script>\
         </body></html>",
    );
    for text in [
        "Self text",
        "Loaded text",
        "Data text",
        "Nobody text",
        "Remark text",
        "Inner text",
        "Parts text",
        "Template text",
        "Fallback text",
        "Far text",
    ] {
        assert!(!doc.content.contains(text), "{text}: {}", doc.content);
    }
    assert_eq!(unseen(&doc), r#"{"text":11}"#);
}

#[test]
fn html_an_id_that_is_an_ordinary_word_can_be_named_by_chance() {
    // Accepted: the program names `text` for something else, and the element is read.
    let doc = read(
        "page.html",
        "<p>Intro</p><div id=\"text\" hidden>Chance text</div>\
         <script>input.type = 'text'</script>",
    );
    assert!(doc.content.contains("Chance text"), "{}", doc.content);
    assert_eq!(unseen(&doc), "");
}

#[test]
fn html_a_large_program_is_read_in_one_pass() {
    // 20,000 ids, and a script of 5 MB that names every second one among words that name none.
    let parts: String = (0..20_000)
        .map(|n| format!("<div id=\"p{n}\" hidden>Part {n}</div>"))
        .collect();
    let mut script = String::with_capacity(5 << 20);
    for n in (0..20_000).step_by(2) {
        script.push_str(&format!("show('p{n}'); var w{n} = \"word {n}, other\";\n"));
    }
    while script.len() < 5 << 20 {
        script.push_str("filler('none', \"#nothing\", `x`);\n");
    }
    let doc = read(
        "page.html",
        &format!("<p>Intro</p>{parts}<script>{script}</script>"),
    );
    assert!(doc.content.contains("Part 19998") && !doc.content.contains("Part 19999"));
    assert_eq!(unseen(&doc), r#"{"text":10000}"#);
}

#[test]
fn html_one_rule_for_what_is_hidden_in_listings_options_and_drawings() {
    // Listings, options and the labels of a drawing read their children directly, past the
    // converter: they ask the same rule, so a part that a control opens or a search finds shows.
    let doc = read(
        "page.html",
        "<p>Intro</p>\
         <pre><span hidden>Private code</span>print(\"Check\")</pre>\
         <pre><span id=\"more\" hidden>Opened code</span>print(\"Second\")</pre>\
         <button onclick=\"show('more')\">Show</button>\
         <pre><span hidden=\"until-found\">Found code</span></pre>\
         <select><option hidden>Secret choice</option><option>Plain choice</option></select>\
         <svg><text style=\"display:none\">Hidden label</text><text>Shown label</text></svg>\
         <my-field style=\"display:none\">Redacted field</my-field>",
    );
    for text in [
        "Intro",
        "Check",
        "Opened code",
        "Second",
        "Found code",
        "Plain choice",
        "Shown label",
    ] {
        assert!(doc.content.contains(text), "{text}: {}", doc.content);
    }
    for text in [
        "Private code",
        "Secret choice",
        "Hidden label",
        "Redacted field",
    ] {
        assert!(!doc.content.contains(text), "{text}: {}", doc.content);
    }
    assert_eq!(unseen(&doc), r#"{"text":4}"#);
}

#[test]
fn xml_spreadsheetml_2003_reads_sheets_formats_merges_and_hides_styles() {
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<?mso-application progid="Excel.Sheet"?>
<Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet"
          xmlns:o="urn:schemas-microsoft-com:office:office"
          xmlns:x="urn:schemas-microsoft-com:office:excel"
          xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet">
  <DocumentProperties xmlns="urn:schemas-microsoft-com:office:office">
    <Author>Reporting Bot</Author>
    <Title>Quarterly Summary</Title>
  </DocumentProperties>
  <Styles>
    <Style ss:ID="Default"><Font ss:FontName="Arial" ss:Size="10"/></Style>
    <Style ss:ID="pct" ss:Parent="Default"><NumberFormat ss:Format="0.0%"/></Style>
    <Style ss:ID="masked"><NumberFormat ss:Format=";;;"/></Style>
  </Styles>
  <Worksheet ss:Name="Summary">
    <Table>
      <Column ss:Index="4" ss:Hidden="1"/>
      <Row>
        <Cell ss:MergeAcross="2"><Data ss:Type="String">Quarterly Banner</Data></Cell>
      </Row>
      <Row>
        <Cell><Data ss:Type="String">Item</Data></Cell>
        <Cell><Data ss:Type="String">Share</Data></Cell>
        <Cell><Data ss:Type="String">Date</Data></Cell>
        <Cell><Data ss:Type="String">SecretCol</Data></Cell>
      </Row>
      <Row>
        <Cell><Data ss:Type="String">Turbine</Data><Comment><ss:Data>Check bearing</ss:Data></Comment></Cell>
        <Cell ss:StyleID="pct"><Data ss:Type="Number">0.125</Data></Cell>
        <Cell><Data ss:Type="DateTime">2026-07-15T00:00:00.000</Data></Cell>
        <Cell><Data ss:Type="String">HiddenColVal</Data></Cell>
        <Cell ss:Index="5" ss:StyleID="masked"><Data ss:Type="Number">99999</Data></Cell>
      </Row>
      <Row ss:Hidden="1">
        <Cell><Data ss:Type="String">HiddenRowVal</Data></Cell>
      </Row>
    </Table>
  </Worksheet>
  <Worksheet ss:Name="Vault">
    <Table>
      <Row><Cell><Data ss:Type="String">HiddenSheetVal</Data></Cell></Row>
    </Table>
    <WorksheetOptions xmlns="urn:schemas-microsoft-com:office:excel">
      <Visible>SheetHidden</Visible>
    </WorksheetOptions>
  </Worksheet>
</Workbook>"#;
    let doc = read("export.xls", xml);
    assert!(doc.content.contains("# Summary"), "{}", doc.content);
    assert!(doc.content.contains("Quarterly Banner"), "{}", doc.content);
    assert!(doc.content.contains("12.5%"), "{}", doc.content);
    assert!(doc.content.contains("2026-07-15"), "{}", doc.content);
    assert_eq!(doc.tables.len(), 1, "{}", doc.content);
    assert_eq!(doc.tables[0].merges.len(), 1);
    for absent in [
        "FontName",
        "Styles",
        "SecretCol",
        "HiddenColVal",
        "HiddenRowVal",
        "HiddenSheetVal",
        "99999",
        "Check bearing",
    ] {
        assert!(!doc.content.contains(absent), "{absent}: {}", doc.content);
    }
    assert_eq!(
        doc.metadata
            .fields
            .get("sheet_names")
            .map(ToString::to_string)
            .as_deref(),
        Some(r#"["Summary"]"#)
    );
    assert_eq!(
        unseen(&doc),
        r#"{"sheets":1,"rows":1,"columns":1,"cells":1,"notes":1}"#
    );
}

#[test]
fn excel_2003_xml_shows_truth_as_its_formats_say() {
    let cell = |style: &str, value: u8| {
        format!(r#"<Cell ss:StyleID="{style}"><Data ss:Type="Number">{value}</Data></Cell>"#)
    };
    let style = |id: &str, name: &str| {
        format!(r#"<Style ss:ID="{id}"><NumberFormat ss:Format="{name}"/></Style>"#)
    };
    let xml = format!(
        r#"<?xml version="1.0"?><Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Styles>{}{}{}</Styles><Worksheet ss:Name="S"><Table><Row>{}{}{}</Row></Table></Worksheet></Workbook>"#,
        style("a", "Yes/No"),
        style("b", "True/False"),
        style("c", "On/Off"),
        cell("a", 1),
        cell("b", 0),
        cell("c", 1),
    );
    let doc = read("a.xls", &xml);
    assert!(
        doc.content.contains("| Yes | False | On |"),
        "{}",
        doc.content
    );
}

#[test]
fn excel_2003_xml_that_names_its_columns_again_and_again_is_refused() {
    let columns = |count: usize| {
        let column = r#"<Column ss:Index="1" ss:Span="16383" ss:Hidden="1"/>"#.repeat(count);
        let xml = format!(
            r#"<?xml version="1.0"?><Workbook xmlns="urn:schemas-microsoft-com:office:spreadsheet" xmlns:ss="urn:schemas-microsoft-com:office:spreadsheet"><Worksheet ss:Name="S"><Table>{column}<Row><Cell><Data ss:Type="String">hidden</Data></Cell></Row></Table></Worksheet></Workbook>"#
        );
        Loader::default().load_bytes("a.xls", xml.into_bytes())
    };
    let doc = columns(64).unwrap();
    assert!(!doc.content.contains("hidden"), "{}", doc.content);
    let error = columns(65).unwrap_err().to_string();
    assert!(error.contains("max_columns"), "{error}");
}

#[test]
fn html_inline_svg_skips_non_rendered_definitions() {
    let doc = read(
        "diagram.html",
        "<p>Diagram</p>\
         <svg>\
           <defs><text>TemplateLabel</text></defs>\
           <symbol id=\"icon\"><text>SymbolLabel</text></symbol>\
           <clipPath id=\"clip\"><text>ClipLabel</text></clipPath>\
           <mask id=\"m\"><text>MaskLabel</text></mask>\
           <pattern id=\"p\"><text>PatternLabel</text></pattern>\
           <marker id=\"mk\"><text>MarkerLabel</text></marker>\
           <metadata><text>MetaLabel</text></metadata>\
           <g><text>VisibleSvgLabel</text></g>\
         </svg>",
    );
    assert!(doc.content.contains("VisibleSvgLabel"), "{}", doc.content);
    for hidden in [
        "TemplateLabel",
        "SymbolLabel",
        "ClipLabel",
        "MaskLabel",
        "PatternLabel",
        "MarkerLabel",
        "MetaLabel",
    ] {
        assert!(!doc.content.contains(hidden), "{hidden}: {}", doc.content);
    }
}

#[test]
fn html_inline_svg_respects_display_and_visibility_presentation_attributes() {
    let doc = read(
        "svg_attrs.html",
        "<p>Lead</p>\
         <svg xmlns=\"http://www.w3.org/2000/svg\">\
           <text>SvgVisible</text>\
           <g display=\"none\"><text visibility=\"visible\">DisplayNoneSubtree</text></g>\
           <g visibility=\"hidden\">\
             <text>VisHiddenGroup</text>\
             <text visibility=\"visible\">VisRevivedChild</text>\
           </g>\
           <text visibility=\"collapse\">VisCollapsedText</text>\
           <text>Prefix <tspan display=\"none\">HiddenTspan</tspan>\
             <tspan visibility=\"hidden\">HiddenSpan<tspan visibility=\"visible\">ShownSpan</tspan></tspan>\
           </text>\
         </svg>\
         <svg display=\"none\"><text>WholeSvgHidden</text></svg>",
    );
    for shown in [
        "Lead",
        "SvgVisible",
        "VisRevivedChild",
        "Prefix",
        "ShownSpan",
    ] {
        assert!(doc.content.contains(shown), "{shown}: {}", doc.content);
    }
    for hidden in [
        "DisplayNoneSubtree",
        "VisHiddenGroup",
        "VisCollapsedText",
        "HiddenTspan",
        "HiddenSpan",
        "WholeSvgHidden",
    ] {
        assert!(!doc.content.contains(hidden), "{hidden}: {}", doc.content);
    }
}
