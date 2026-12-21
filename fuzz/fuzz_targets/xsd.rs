//! XSD documents: any bytes compile or fail cleanly, and what compiles
//! survives the `.exig` round trip.
#![no_main]

use exi::grammar::GrammarSet;
use exi::strings::{GlobalConfig, GlobalStrings};
use exi::xsd::XsdCompiler;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The sanitizer makes a grammar near the default cap take longer than
    // the 10 second limit, though nothing is wrong with it. One of 9,000
    // states took 12 seconds to write as `.exig`.
    let compiler = XsdCompiler::new().max_states(4_000);
    let Ok(set) = compiler.document("main.xsd", data).compile("main.xsd")
    else {
        return;
    };
    let again = GrammarSet::from_exig(&set.to_exig().unwrap()).unwrap();
    assert_eq!(set.digest().unwrap(), again.digest().unwrap());
    let strings = GlobalStrings::new(GlobalConfig::new()).unwrap();
    set.attach(&strings).unwrap();
});
