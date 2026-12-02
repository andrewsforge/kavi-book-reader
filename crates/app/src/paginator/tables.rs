//! Table primitives of supplied hosts and the scroll document's table fragments.

mod measure;

macro_rules! script {
    () => {
        concat!(
            $crate::paginator::tables::measure_script!(),
            r#"  // Owner-local table state of supplied hosts: retained cells for oversized-cell
  // metrics, released with their hosts by the owner's closeTables.
  function tableMeasurement(owner){
    if(owner.tableMeasurement)return owner.tableMeasurement;
    var state={tables:new Map(),cells:new Map(),hosts:new Set()};owner.tableMeasurement=state;
    owner.closeTables=function(){state.hosts.forEach(function(host){host.remove();});state.hosts.clear();state.tables.clear();state.cells.clear();};
    return state;
  }
  P.measureHostTableUnits=tableUnitMetrics;
"#
        )
    };
}

#[cfg(all(debug_assertions, feature = "trace_logs"))]
macro_rules! trace {
    (listen) => { "var kaviTableTrace=function(e){ dioxus.send('table_geometry '+JSON.stringify(e.detail)); }; window.addEventListener('kavi:table-geometry',kaviTableTrace);\n" };
    (stop) => { "window.removeEventListener('kavi:table-geometry',kaviTableTrace);\n" };
    (begin) => { "var tableStarted=performance.now();" };
    (captured) => { "window.dispatchEvent(new CustomEvent('kavi:table-geometry',{detail:{phase:'captured',count:pending.length,ms:performance.now()-tableStarted,epoch:P.rustEpoch}}));" };
    (measured) => { "tables.forEach(function(t){var occupied=t.height+t.margin_top+t.margin_bottom;window.dispatchEvent(new CustomEvent('kavi:table-geometry',{detail:{phase:'applied',block:t.block,atom:t.atom,end:t.end,width:t.width,height:t.height,occupied:occupied,rows:t.rows.length,parts:t.parts.length,pageHeight:size().h,oversized:occupied>size().h}}));});\n" };
    (verify) => { r#"  function verifyTableFragments(root){
    if(!root.isConnected||!P.tableFragments)return;
    var tables=(root.matches&&root.matches('table'))?[root]:Array.from(root.querySelectorAll('table'));
    tables.forEach(function(table){
      var expected=P.tableFragments.get(table);if(expected==null)return;
      var actual=table.getBoundingClientRect().height;
      if(actual>expected+0.0625){
window.dispatchEvent(new CustomEvent('kavi:table-geometry',{detail:{phase:'render-mismatch',expected:expected,actual:actual,epoch:P.rustEpoch}}));
      }
    });
  }
"# };
    (verify_call) => { "verifyTableFragments(shell);" };
    (units_begin) => { "var unitsStarted=performance.now();" };
    (units_end) => { "window.dispatchEvent(new CustomEvent('kavi:table-geometry',{detail:{phase:'units',sequence:batch.sequence,units:batch.inputs.length,cells:batch.cells.length,ms:performance.now()-unitsStarted,epoch:P.rustEpoch}}));" };
}
#[cfg(not(all(debug_assertions, feature = "trace_logs")))]
macro_rules! trace {
    ($event:tt) => {
        ""
    };
}

pub(super) use measure::script as measure_script;
pub(super) use script;
pub(super) use trace;
