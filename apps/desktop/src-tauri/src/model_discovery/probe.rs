//! An explicitly authorized, bounded inference request. No tool is executed
//! and no provider response text leaves this module.
use super::*;
use serde_json::json;

const TOOL: &str = "cbm_probe";
const MAX_RESPONSE: u64 = 512 * 1024;
const IMAGES: [(&str, &str); 4] = [
    ("BLUE", "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFUlEQVR4nGNgYPhPIhrVMKph2GoAAJLb/wFh5Z4RAAAAAElFTkSuQmCC"),
    ("GREEN", "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAFUlEQVR4nGNg+M9AGhrVMKph+GoAAJHq/wEkpOWMAAAAAElFTkSuQmCC"),
    ("RED", "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4z8BAEiJN9aiGUQ1DSgMAkPn/Afnh+ngAAAAASUVORK5CYII="),
    ("YELLOW", "iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAF0lEQVR4nGP4/5+BJESa6lENoxqGlAYAH+L+EED8VJoAAAAASUVORK5CYII=")
];

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Probe {
    Inference,
    ToolCalling,
    Vision,
    Reasoning,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Input {
    connection: DiscoveryInput,
    model_id: String,
    test: Probe,
    confirmed: bool,
}

#[derive(Serialize)]
pub(crate) struct ResultView {
    status: Status,
    observed: Option<bool>,
}

#[tauri::command]
pub(crate) async fn probe_connection_model(
    state: tauri::State<'_, ManagedState>,
    input: Input,
) -> Result<ResultView, String> {
    let error = |status| ResultView {
        status,
        observed: None,
    };
    if !input.confirmed
        || input.model_id.is_empty()
        || input.model_id.len() > 512
        || input.model_id.chars().any(char::is_control)
    {
        return Ok(error(Status::InvalidInput));
    }
    let Some(flight) = Flight::claim() else {
        return Ok(error(Status::Busy));
    };
    let state = state.inner().clone();
    Ok(tauri::async_runtime::spawn_blocking(move || {
        let _flight = flight;
        let result = (|| {
            let url = inference_url(validated_url(&input.connection)?, input.connection.protocol)?;
            let key = {
                let store = state.store().map_err(|_| Status::CredentialUnavailable)?;
                key_from_store(&store, &input.connection, crate::secrets::get)?
            };
            let headers = request_headers(&input.connection, key.as_deref())?;
            Ok(request(
                url,
                headers,
                input.connection.protocol,
                input.test,
                &input.model_id,
            ))
        })();
        result.unwrap_or_else(error)
    })
    .await
    .unwrap_or_else(|_| error(Status::NetworkError)))
}

pub(crate) fn inference_url(mut url: Url, protocol: ApiProtocol) -> Result<Url, Status> {
    if url.query().is_some() {
        return Err(Status::InvalidInput);
    }
    let suffix = match protocol {
        ApiProtocol::ChatCompletions => "/chat/completions",
        ApiProtocol::Responses => "/responses",
        ApiProtocol::Messages => "/messages",
    };
    let path = url.path().trim_end_matches('/');
    let terminal = ["/chat/completions", "/responses", "/messages"]
        .iter()
        .find(|suffix| path.ends_with(**suffix));
    let route = if let Some(terminal) = terminal {
        if *terminal != suffix {
            return Err(Status::InvalidInput);
        }
        path.to_owned()
    } else {
        let base = path.strip_suffix("/models").unwrap_or(path);
        format!("{}{suffix}", if base.is_empty() { "/v1" } else { base })
    };
    url.set_path(&route);
    Ok(url)
}

fn payload(protocol: ApiProtocol, test: Probe, id: &str, image_data: &str) -> Value {
    let question = match test {
        Probe::ToolCalling => "Call the cbm_probe function with an empty object.",
        Probe::Vision => "What color is the image? Reply BLUE, GREEN, RED, or YELLOW.",
        Probe::Reasoning | Probe::Inference => "Reply OK.",
    };
    let schema = json!({"type":"object","properties":{},"additionalProperties":false});
    let image = format!("data:image/png;base64,{image_data}");
    match protocol {
        ApiProtocol::ChatCompletions => {
            let mut data =
                json!({"model":id,"messages":[{"role":"user","content":question}],"max_tokens":24});
            match test {
                Probe::Vision => {
                    data["messages"][0]["content"] = json!([{"type":"text","text":question},{"type":"image_url","image_url":{"url":image}}])
                }
                Probe::ToolCalling => {
                    data["tools"] =
                        json!([{"type":"function","function":{"name":TOOL,"parameters":schema}}]);
                    data["tool_choice"] = json!({"type":"function","function":{"name":TOOL}});
                }
                Probe::Reasoning => {
                    data.as_object_mut().unwrap().remove("max_tokens");
                    data["max_completion_tokens"] = json!(32);
                    data["reasoning_effort"] = json!("low");
                }
                Probe::Inference => {}
            }
            data
        }
        ApiProtocol::Responses => {
            let mut data =
                json!({"model":id,"input":question,"max_output_tokens":32,"store":false});
            match test {
                Probe::Vision => {
                    data["input"] = json!([{"role":"user","content":[{"type":"input_text","text":question},{"type":"input_image","image_url":image,"detail":"low"}]}])
                }
                Probe::ToolCalling => {
                    data["tools"] = json!([{"type":"function","name":TOOL,"parameters":schema}]);
                    data["tool_choice"] = json!({"type":"function","name":TOOL});
                }
                Probe::Reasoning => data["reasoning"] = json!({"effort":"low"}),
                Probe::Inference => {}
            }
            data
        }
        ApiProtocol::Messages => {
            let mut data =
                json!({"model":id,"messages":[{"role":"user","content":question}],"max_tokens":32});
            match test {
                Probe::Vision => {
                    data["messages"][0]["content"] = json!([{"type":"text","text":question},{"type":"image","source":{"type":"base64","media_type":"image/png","data":image_data}}])
                }
                Probe::ToolCalling => {
                    data["tools"] = json!([{"name":TOOL,"description":"No-op capability probe","input_schema":schema}]);
                    data["tool_choice"] = json!({"type":"tool","name":TOOL});
                }
                Probe::Reasoning => data["thinking"] = json!({"type":"adaptive"}),
                Probe::Inference => {}
            }
            data
        }
    }
}

fn request(
    url: Url,
    headers: BTreeMap<String, String>,
    protocol: ApiProtocol,
    test: Probe,
    id: &str,
) -> ResultView {
    let work = || -> Result<ResultView, Status> {
        let agent = agent(&url, TIMEOUT);
        let mut builder = agent.post(crate::platform::endpoint(url.as_str()));
        for (name, value) in headers {
            if name != "content-type" {
                builder = builder.header(name, value);
            }
        }
        let (color, image) = IMAGES[usize::from(uuid::Uuid::new_v4().as_bytes()[0]) % IMAGES.len()];
        let mut response = builder
            .send_json(payload(protocol, test, id, image))
            .map_err(|_| Status::NetworkError)?;
        let status = response.status().as_u16();
        if !matches!(status, 200 | 400 | 422) {
            return Err(http_status(status));
        }
        let body = response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE)
            .read_to_vec()
            .map_err(|_| Status::SchemaError)?;
        let body: Value = serde_json::from_slice(&body).map_err(|_| Status::SchemaError)?;
        if status != 200 {
            let feature = match test {
                Probe::Vision => "image",
                Probe::ToolCalling => "tools",
                Probe::Reasoning => "reasoning",
                Probe::Inference => return Err(Status::Unsupported),
            };
            // A generic 400/422 (including an unknown wire parameter) proves no
            // model-level absence. Only a structured explicit feature refusal does.
            let observed = (body["error"]["code"] == "unsupported_feature"
                && body["error"]["param"] == feature)
                .then_some(false);
            return Ok(ResultView {
                status: Status::Unsupported,
                observed,
            });
        }
        observe(protocol, test, &body, color)
    };
    work().unwrap_or_else(|status| ResultView {
        status,
        observed: None,
    })
}

fn observe(
    protocol: ApiProtocol,
    test: Probe,
    body: &Value,
    expected_color: &str,
) -> Result<ResultView, Status> {
    let has_text = |value: &Value| value.as_str().is_some_and(|text| !text.trim().is_empty());
    let color = |value: &Value| {
        value
            .as_str()
            .is_some_and(|text| text.trim().eq_ignore_ascii_case(expected_color))
    };
    let found = match protocol {
        ApiProtocol::ChatCompletions => {
            let message = &body["choices"][0]["message"];
            if message["role"] != "assistant" {
                return Err(Status::SchemaError);
            }
            match test {
                Probe::Inference => has_text(&message["content"]),
                Probe::Vision => color(&message["content"]),
                Probe::Reasoning => {
                    has_text(&message["reasoning_content"])
                        || message["reasoning_details"]
                            .as_array()
                            .is_some_and(|items| !items.is_empty())
                }
                Probe::ToolCalling => message["tool_calls"].as_array().is_some_and(|items| {
                    items
                        .iter()
                        .any(|item| item["type"] == "function" && item["function"]["name"] == TOOL)
                }),
            }
        }
        ApiProtocol::Responses => {
            let output = body["output"].as_array().ok_or(Status::SchemaError)?;
            if body["object"] != "response" {
                return Err(Status::SchemaError);
            }
            output.iter().any(|item| match test {
                Probe::Reasoning => item["type"] == "reasoning",
                Probe::ToolCalling => item["type"] == "function_call" && item["name"] == TOOL,
                Probe::Inference | Probe::Vision => {
                    item["type"] == "message"
                        && item["content"].as_array().is_some_and(|items| {
                            items.iter().any(|content| {
                                content["type"] == "output_text"
                                    && if matches!(test, Probe::Vision) {
                                        color(&content["text"])
                                    } else {
                                        has_text(&content["text"])
                                    }
                            })
                        })
                }
            })
        }
        ApiProtocol::Messages => {
            let content = body["content"].as_array().ok_or(Status::SchemaError)?;
            if body["type"] != "message" || body["role"] != "assistant" {
                return Err(Status::SchemaError);
            }
            content.iter().any(|item| match test {
                Probe::Inference => item["type"] == "text" && has_text(&item["text"]),
                Probe::Vision => item["type"] == "text" && color(&item["text"]),
                Probe::Reasoning => {
                    item["type"] == "thinking" || item["type"] == "redacted_thinking"
                }
                Probe::ToolCalling => item["type"] == "tool_use" && item["name"] == TOOL,
            })
        }
    };
    Ok(ResultView {
        status: Status::Available,
        observed: found.then_some(true),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn explicit_loopback_probe_is_a_bounded_post_and_returns_only_observation() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        ))
        .unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut byte = [0u8; 1];
            while !bytes.ends_with(b"\r\n\r\n") {
                socket.read_exact(&mut byte).unwrap();
                bytes.push(byte[0]);
            }
            let headers = String::from_utf8(bytes).unwrap();
            assert!(headers.starts_with("POST /v1/chat/completions HTTP/1.1"));
            let length: usize = headers
                .lines()
                .find_map(|line| {
                    let (name, content) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| content.trim().parse().unwrap())
                })
                .unwrap();
            let mut input = vec![0; length];
            socket.read_exact(&mut input).unwrap();
            let input: Value = serde_json::from_slice(&input).unwrap();
            assert_eq!(input["max_tokens"], 24);
            assert_eq!(input["tool_choice"]["function"]["name"], TOOL);
            let response = json!({"choices":[{"message":{"role":"assistant","content":"fixture-private-output","tool_calls":[{"type":"function","function":{"name":TOOL}}]}}]}).to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        });
        let result = request(
            url,
            BTreeMap::new(),
            ApiProtocol::ChatCompletions,
            Probe::ToolCalling,
            "fixture-model",
        );
        server.join().unwrap();
        assert_eq!(result.observed, Some(true));
        assert!(!serde_json::to_string(&result)
            .unwrap()
            .contains("fixture-private"));
        let ordinary = json!({"choices":[{"message":{"role":"assistant","content":"OK"}}]});
        assert_eq!(
            observe(
                ApiProtocol::ChatCompletions,
                Probe::Reasoning,
                &ordinary,
                ""
            )
            .unwrap()
            .observed,
            None
        );
        let image_response = json!({"choices":[{"message":{"role":"assistant","content":"BLUE"}}]});
        assert_eq!(
            observe(
                ApiProtocol::ChatCompletions,
                Probe::Vision,
                &image_response,
                "RED"
            )
            .unwrap()
            .observed,
            None
        );
    }
}
