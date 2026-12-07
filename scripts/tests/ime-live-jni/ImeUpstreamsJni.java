package com.openless.app;

import org.json.JSONArray;
import org.json.JSONObject;

// Host-only declarations; signatures and C++ JNI implementation are production ones.
class OpenLessRime {
    static native String nativeRequest(String operation, String session, String argument);
    static native void nativeShutdown();
}
class OpenLessNative {
    static native String nativeImeActorLiveCall(String operation, String handle, String payload);
}
public class ImeUpstreamsJni {
    private static int request;
    private static JSONObject ok(String wire) {
        JSONObject value = new JSONObject(wire);
        if (!value.optBoolean("ok")) throw new AssertionError(value);
        return value;
    }
    private static JSONObject rime(String op, String session, String arg) {
        return ok(OpenLessRime.nativeRequest(op, session, arg));
    }
    private static JSONObject core(String op, String handle, JSONObject payload) {
        return ok(OpenLessNative.nativeImeActorLiveCall(op, handle, payload.toString()));
    }
    private static JSONArray dispatch(String handle, JSONObject command) {
        JSONObject envelope = new JSONObject().put("version", 1).put("request", "" + (++request)).put("command", command);
        JSONArray events=new JSONObject(core("dispatch", handle, envelope).getString("response")).getJSONArray("events");
        for(int i=0;i<events.length();++i) {
            if(events.getJSONObject(i).getString("event").equals("rejected")) throw new AssertionError(events);
        }
        return events;
    }
    private static JSONObject event(JSONArray events, String name) {
        for (int i=0; i<events.length(); ++i) {
            JSONObject item=events.getJSONObject(i);
            if (item.getString("event").equals(name)) return item;
        }
        throw new AssertionError("Missing " + name + ": " + events);
    }
    public static void main(String[] args) {
        System.load(System.getenv("IME_PRO_RIME_LIBRARY"));
        System.load(System.getenv("IME_LIVE_JNI_LIBRARY"));
        String data=System.getenv("IME_PRO_RIME_DATA");
        rime("initialize", data, args[0]);
        String decoder=rime("create_exact", "", "").getString("session");
        String[][] schemes={{"flypy","nihc"},{"natural","nihk"},{"microsoft","nihk"},{"sogou","nihk"},
                            {"abc","nihk"},{"pyjj","nihd"},{"ziguang","nihd"},{"full","konglong"}};
        for (String[] scheme:schemes) {
            String handle=core("create", "", new JSONObject().put("dataset","101").put("replica","auto").put("asset_dir",data)).getString("handle");
            try {
                JSONObject selection=new JSONObject().put("start",0).put("end",0);
                core("state",handle,new JSONObject().put("editor","1").put("document_revision","1").put("selection",selection)
                    .put("field","normal").put("verified",true).put("composing_region",false).put("document",""));
                dispatch(handle,new JSONObject().put("command","enter_editor").put("editor","1").put("field","normal").put("allow_learning",false).put("target","verified"));
                JSONObject refresh=new JSONObject().put("command","refresh_context").put("document_revision","1").put("selection",selection)
                    .put("composition",scheme[1]).put("before","").put("after","");
                dispatch(handle,new JSONObject(refresh.toString()).put("composition",""));
                dispatch(handle,new JSONObject().put("command","configure_pro").put("config",new JSONObject().put("scheme",scheme[0]).put("emoji",true)));
                JSONObject state=event(dispatch(handle,refresh),"state");
                JSONObject plan=event(dispatch(handle,new JSONObject().put("command","plan_pro").put("scope",state.getJSONObject("scope")).put("input",scheme[1]).put("english",false)),"pro_planned");
                JSONArray results=new JSONArray();
                for (Object query:plan.getJSONArray("queries")) {
                    rime("clear",decoder,"");
                    for (char key:query.toString().toCharArray()) rime("key",decoder,""+(int)key);
                    JSONObject decoded=rime("candidates",decoder,"");
                    JSONArray candidates=decoded.getJSONArray("candidates");
                    JSONArray bounded=new JSONArray();
                    for(int i=0;i<Math.min(16,candidates.length());++i) bounded.put(candidates.getString(i));
                    results.put(bounded);
                }
                JSONObject snapshot=event(dispatch(handle,new JSONObject().put("command","publish_pro").put("ticket",plan.get("ticket")).put("results",results)
                    .put("clock",new JSONObject().put("year",2026).put("month",12).put("day",5).put("hour",9).put("minute",7))),"state").getJSONObject("snapshot");
                JSONArray rows=snapshot.getJSONArray("candidates");
                String expected=scheme[0].equals("full")?"恐龙":"你好";
                if(!rows.getJSONObject(0).getString("text").equals(expected)) throw new AssertionError(scheme[0]+rows);
                if(scheme[0].equals("full") && !rows.toString().contains("🦖")) throw new AssertionError(rows);
                if(!core("take",handle,new JSONObject()).isNull("write")) throw new AssertionError("Preview wrote editor");
            } finally { core("destroy",handle,new JSONObject()); }
        }
        rime("destroy",decoder,"");
        System.out.println("PASS: production Rime JNI -> Core JNI: 7 double-pinyin schemes + upstream emoji; preview has zero editor writes");
        OpenLessRime.nativeShutdown();
    }
}
