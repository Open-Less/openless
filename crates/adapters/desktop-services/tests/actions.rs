use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use openless_assist_contract::*;
use openless_desktop_services::Actions;
use openless_values::OperationId;
use serde_json::{Value, json};
use std::convert::Infallible;
use tokio::net::TcpListener;

async fn server(version: &'static str, ack: u16) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let service = service_fn(move |req: Request<Incoming>| async move {
                let (head, body) = req.into_parts();
                let body = body.collect().await.unwrap().to_bytes();
                let rpc: Value = serde_json::from_slice(&body).unwrap();
                let method = rpc["method"].as_str().unwrap();
                let mut response = Response::builder();
                if method != "initialize" {
                    assert_eq!(head.headers["mcp-protocol-version"], version);
                    assert_eq!(head.headers["mcp-session-id"], "fixture");
                }
                let result = match method {
                    "initialize" => {
                        response = response.header("Mcp-Session-Id", "fixture");
                        json!({"protocolVersion":version,"capabilities":{"tools":{}}})
                    }
                    "notifications/initialized" => {
                        assert!(rpc.get("id").is_none());
                        return Ok::<_, Infallible>(
                            response.status(ack).body(Full::new(Bytes::new())).unwrap(),
                        );
                    }
                    "tools/list" => json!({"tools":[{"name":"echo"}]}),
                    "tools/call" => {
                        assert_eq!(
                            rpc["params"],
                            json!({"name":"echo","arguments":{"text":"Hello"}})
                        );
                        json!({"content":[{"type":"text","text":"Echoed"}]})
                    }
                    _ => panic!(),
                };
                let reply = json!({"jsonrpc":"2.0","result":result,"id":rpc["id"]});
                let data = if method == "tools/list" {
                    response = response.header("content-type", "text/event-stream; charset=utf-8");
                    let mut stream =
                        ": ping\r\n\r\ndata: {\"jsonrpc\":\"2.0\",\"id\":99,\"result\":{}}\r\n\r\n"
                            .to_owned();
                    for line in serde_json::to_string_pretty(&reply).unwrap().lines() {
                        stream.push_str(&format!("data: {line}\r\n"));
                    }
                    stream.push_str("\r\n");
                    stream
                } else {
                    reply.to_string()
                };
                Ok(response.body(Full::new(Bytes::from(data))).unwrap())
            });
            // A request can finish as soon as its matching SSE event arrives.
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        }
    });
    url
}

#[tokio::test]
async fn negotiated_http_session_accepts_multiline_events_and_matching_rpc_only() {
    let actions = Actions::default();
    let endpoint = server("2025-03-26", 200).await;
    let output = actions
        .execute(AuthorizedAction {
            proposal: ActionProposal {
                operation: OperationId(1),
                action: Action::Computer {
                    server: endpoint,
                    tool: "echo".into(),
                    arguments: vec![("text".into(), "Hello".into())],
                },
                risk: Risk::ReadOnly,
            },
            authorization: Authorization::Policy,
        })
        .await;
    assert_eq!(output.as_deref(), Ok("Echoed"));
}

#[tokio::test]
async fn health_distinguishes_protocol_authentication_and_tool_errors() {
    let actions = Actions::default();
    for (version, ack, tool, expected) in [
        ("2025-06-18", 200, "echo", ServerHealth::Ready),
        ("2025-11-25", 202, "unknown", ServerHealth::ToolUnavailable),
        (
            "2025-06-18",
            403,
            "echo",
            ServerHealth::AuthenticationRequired,
        ),
        ("unsupported", 202, "echo", ServerHealth::Unreachable),
    ] {
        let url = server(version, ack).await;
        assert_eq!(actions.check(url, tool.into()).await, Ok(expected));
    }
    assert_eq!(
        actions.check("file:///invalid".into(), "tool".into()).await,
        Ok(ServerHealth::Unreachable)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn agent_receives_every_prompt_in_the_selected_workspace_and_reports_failures_privately() {
    use openless_values::LocationId;
    use std::{fs, os::unix::fs::PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("local bin");
    fs::create_dir(&bin).unwrap();
    let executable = bin.join("fixture-coding-agent");
    fs::write(
        &executable,
        r#"#!/bin/sh
[ -f approved ] || exit 1
IFS= read -r prompt
if [ "$prompt" = fail ]; then
    printf '%70000s\nfixture failed\n' '' >&2
    exit 2
fi
printf '%s/%s' "$4" "$prompt"
"#,
    )
    .unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let workspace = root.path().join("project");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("approved"), []).unwrap();
    let request = |workspace, text: &str, risk| AuthorizedAction {
        proposal: ActionProposal {
            operation: OperationId(3),
            action: Action::CodingAgent {
                instruction: text.into(),
                workspace,
            },
            risk,
        },
        authorization: Authorization::Policy,
    };
    let actions = Actions::with_executable("fixture-coding-agent").with_search_paths(vec![bin]);
    let pwd = |id| request(id, "pwd", Risk::ReadOnly);
    assert_eq!(
        actions.execute(pwd(LocationId(0))).await,
        Err(AssistError::Unauthorized)
    );
    let old = actions.grant(root.path()).unwrap();
    let approved = actions.grant(&workspace).unwrap();
    assert_eq!(
        actions.execute(pwd(old)).await,
        Err(AssistError::Unauthorized)
    );
    assert_eq!(
        actions.execute(pwd(approved)).await.as_deref(),
        Ok("read-only/pwd")
    );
    let edit = request(approved, "rename * to $HOME", Risk::ModifiesState);
    assert_eq!(
        actions.execute(edit).await.as_deref(),
        Ok("workspace-write/rename * to $HOME")
    );
    let absolute = Actions::with_executable(executable);
    let id = absolute.grant(&workspace).unwrap();
    let failed = request(id, "fail", Risk::ReadOnly);
    assert_eq!(
        absolute.execute(failed).await,
        Err(AssistError::ExecutionFailed)
    );
    assert!(absolute.take_agent_error(OperationId(4)).is_none());
    assert_eq!(
        absolute.take_agent_error(OperationId(3)).as_deref(),
        Some("fixture failed")
    );
    assert!(absolute.take_agent_error(OperationId(3)).is_none());
    fs::rename(&workspace, root.path().join("moved")).unwrap();
    fs::create_dir(&workspace).unwrap();
    assert_eq!(
        actions.execute(pwd(approved)).await,
        Err(AssistError::Unauthorized)
    );
}
