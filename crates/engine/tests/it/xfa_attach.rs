//! A form button that attaches a file the user picks, and lists it in the form.

use std::sync::Arc;
use std::time::Duration;

use pdfcraft_engine::js::{InteractiveEvent, PickedFile, Prompt};
use pdfcraft_engine::{DocId, Session};

/// A form whose button attaches a file under a name of its own and adds a line for it, as forms that take attachments do.
const FORM: &str = r#"<xdp:xdp xmlns:xdp="http://ns.adobe.com/xdp/">
<template xmlns="http://www.xfa.org/schema/xfa-template/3.3/"><subform name="form" layout="tb">
 <pageSet><pageArea name="p"><contentArea x="36pt" y="36pt" w="540pt" h="720pt"/><medium short="612pt" long="792pt"/></pageArea></pageSet>
 <variables><script name="files" contentType="application/x-javascript">
function attach(doc, id, lines) {
  doc.importDataObject(id);
  var all = doc.dataObjects, added = null, size = 0;
  if (all == null) return false;
  for (var i = 0; i &lt; all.length; i++) { size += all[i].size; if (all[i].name == id) added = all[i]; }
  if (added == null) return false;
  if (size &gt; 20) { app.alert("Too large"); doc.removeDataObject(id); return false; }
  lines.addInstance();
  var line = list.resolveNode("line[" + (lines.count - 1) + "]");
  line.file.rawValue = added.path;
  line.type.rawValue = added.MIMEType;
  line.size.rawValue = added.size;
  line.key.rawValue = added.name;
  return true;
}</script></variables>
 <subform name="list" layout="tb">
  <field name="add" w="100pt" h="20pt"><ui><button/></ui><bind match="none"/>
   <event activity="click"><script contentType="application/x-javascript">files.attach(event.target, "N01_7", xfa.form.form.list._line);</script></event></field>
  <subform name="line" layout="tb"><occur min="0" max="-1" initial="0"/>
   <field name="file" w="200pt" h="20pt"><ui><textEdit/></ui></field>
   <field name="type" w="200pt" h="20pt"><ui><textEdit/></ui></field>
   <field name="size" w="200pt" h="20pt"><ui><numericEdit/></ui></field>
   <field name="key" w="200pt" h="20pt"><ui><textEdit/></ui></field>
  </subform>
 </subform>
</subform></template>
<xfa:datasets xmlns:xfa="http://www.xfa.org/schema/xfa-data/1.0/"><xfa:data><form><list/></form></xfa:data></xfa:datasets></xdp:xdp>"#;

/// Click the button and give it `file`; the messages it shows are closed. Returns what they said.
fn click(s: &mut Session, id: DocId, file: Option<&[u8]>) -> Vec<String> {
    let button = s.get(id).expect("the document").form.iter().find(|f| f.name.starts_with("add")).expect("the button").name.clone();
    let run = s.start_javascript_target(id, "", Some(&button), None).expect("starts");
    let mut said = Vec::new();
    loop {
        match run.receiver.recv_timeout(Duration::from_secs(60)).expect("goes on") {
            InteractiveEvent::Prompt(Prompt::File(slot), reply) => {
                if let Some(bytes) = file {
                    slot.put(PickedFile { name: "Příloha.pdf".into(), bytes: bytes.into(), mime: Some("application/pdf".into()) });
                }
                reply.send(file.map(|_| "Příloha.pdf".into())).expect("the script waits");
            }
            InteractiveEvent::Prompt(Prompt::Alert(m), reply) => {
                said.push(m.text);
                reply.send(None).expect("the script waits");
            }
            InteractiveEvent::Prompt(other, _) => panic!("{other:?}"),
            InteractiveEvent::Complete(o) => {
                let o = s.finish_javascript(run, o).expect("the click is kept");
                assert_eq!(o.error, None);
                return said;
            }
        }
    }
}

fn opened() -> (Session, DocId) {
    let mut s = Session::new();
    let id = s.open("form.pdf", None, Arc::new(pdfcraft_xfa::fixtures::shell(FORM)), None).expect("opens");
    (s, id)
}

fn values(s: &Session, id: DocId) -> Vec<String> {
    let doc = s.get(id).expect("the document");
    doc.form.iter().filter(|f| !f.name.starts_with("add")).map(|f| f.value.concat()).collect()
}

#[test]
fn a_file_the_user_picks_is_attached_and_listed() {
    let (mut s, id) = opened();
    assert!(click(&mut s, id, Some(b"made up")).is_empty());
    assert_eq!(values(&s, id), ["Příloha.pdf", "application/pdf", "7", "N01_7"]);
    let saved = s.save_bytes(id).expect("saves");
    let doc = pdfcraft_cos::Document::open(saved).expect("opens");
    let kept = pdfcraft_organize::attachment_metadata(&doc).expect("read");
    let kept: Vec<_> = kept.iter().map(|f| (f.name.as_str(), f.path.as_str(), f.size)).collect();
    assert_eq!(kept, [("N01_7", "Příloha.pdf", Some(7))], "found by the form's name for it, shown by its own");
}

#[test]
fn with_no_file_picked_nothing_is_attached() {
    let (mut s, id) = opened();
    assert!(click(&mut s, id, None).is_empty());
    assert!(values(&s, id).is_empty());
    assert!(s.get(id).expect("the document").info.attachments.is_empty());
}

#[test]
fn a_form_can_take_a_picked_file_out_again() {
    let (mut s, id) = opened();
    assert_eq!(click(&mut s, id, Some(&[b'x'; 21])), ["Too large"]);
    assert!(values(&s, id).is_empty());
    assert!(s.get(id).expect("the document").info.attachments.is_empty());
}
