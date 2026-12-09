<h1>A tour of The Software</h1>
This is a document of The Software: text with markup, edited as it shows. Every kind of formatting it knows is here, and the editor knows what each one <i>means</i>.

<h2>Formatting text</h2>
Text can be <b>bold</b>, <i>italic</i>, <b>both <i>at once</i></b>, or <code>code in the text</code>, which is kept as it is: <code>*not bold*</code>. Type a backslash and a name, then Tab: <code>\bold</code>, <code>\italic</code>, <code>\code</code>, <code>\link</code>, <code>\anchor</code>; alone at the start of a line, <code>\h2</code>, <code>\item</code>, <code>\numbered</code>, <code>\check</code>, <code>\block</code> or <code>\verse</code>.

Every line is a paragraph, justified as the window is wide: Enter starts a new one.
An empty line is an empty paragraph.

<h2>Verse</h2>
A verse keeps its lines as they are typed, on the left:
<verse>
Enter breaks the line, and the verse goes on;
  the spaces a line starts with stay,
and an empty line sets a <i>stanza</i> apart.

Type <code>\verse</code> alone on a line, then Tab, to start one.
</verse>
In a verse, <code>.</code> separates poetic syllables and <code>'</code> stresses one (<code>\.</code> and <code>\'</code> type them as they are); once it is scanned, a space separates them too. Each line counts its syllables up to its last stressed one:
<verse>
ˈAs‧ˈ ar‧mas‧ˈ e os‧ ba‧ˈrões‧ as‧si‧na‧ˈla‧dos,
Que‧ da o‧ci‧ˈden‧tal‧ˈ prai‧a ‧lu‧si‧ˈta‧na,
</verse>

<h2>Quotes</h2>
A quote holds paragraphs and verses, set in, a bar on its left. Type <code>\quote</code> alone on a line, then Tab; <code>\verse</code> at the start of one of its paragraphs makes it a verse in the quote:
<quote>
Enter goes on in the quote, each line a paragraph of it.
<verse>
And its verses keep their lines
  as any verse does.
</verse>
</quote>

<h2>Lists and tasks</h2>
<ul>
<li>A bullet item
  <ul>
  <li>nested one level down</li>
  </ul>
</li>
</ul>
<ol>
<li>A numbered item</li>
<li>and the next one</li>
</ol>
<ul>
<li><input type="checkbox" checked/> Write the tour</li>
<li><input type="checkbox"/> Read it in the window</li>
<li><input type="checkbox"/> Follow every link</li>
</ul>

<h2>Code</h2>
Blocks of code are verbatim, in a language:
<pre lang="rust">
fn main() {
    println!("&lt;b&gt;is not bold here&lt;/b&gt;");
}
</pre>
Enter goes on in the block; Enter on its empty last line ends it.

<h2 tags="example">Tags</h2>
A title, a block of code, an image or the document can have tags, words saying what it is for: this title is tagged <code>example</code>, shown on its right. Type <code>\tag</code>, then Tab, to give one (or take it away); those that mean something are offered. What is tagged <code>hidden</code> is not exported:
<h3 tags="hidden">A note to self</h3>
Not on the page, nor in Markdown.

<h2>Links and anchors</h2>
A link goes to a place: a title, by its slug (<a href="#code">the code</a>), an <a id="here"></a>anchor (<a href="#here">here</a>), a line and a character (<a href="@3.5">line 3</a>), or another document (<a href="./missing">one that does not exist yet</a>).
