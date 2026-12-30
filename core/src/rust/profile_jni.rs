//! In-process profile adapter. Never log input bytes, response or parse errors.
use jni::{
    objects::{JByteArray, JObject},
    sys::{jbyteArray, jint},
    JNIEnv,
};
use rust_profile_import as profile;

const MAX_REQUEST: usize = 384 * 1024;
const MAX_RESULT: usize = 16 << 20;

fn execute(op: jint, source: &[u8], request: &[u8]) -> Option<Vec<u8>> {
    if source.len() > profile::MAX_BYTES
        || request.len() > MAX_REQUEST
        || (op == 8) != source.is_empty()
        || (op <= 4 || matches!(op, 9 | 10)) != request.is_empty()
    {
        return None;
    }
    let result = match op {
        1 | 2 => {
            let origin = if op == 1 {
                profile::Origin::LocalFile
            } else {
                profile::Origin::Fetched
            };
            profile::normalize_primary_bytes(source, origin).ok()?
        }
        3 => match profile::checked_runtime(source) {
            Ok(runtime) => format!("ok:{runtime}").into_bytes(),
            Err(error) => error.diagnostic_code().as_bytes().to_vec(),
        },
        4 => {
            profile::project_home_regions(source, |names| serde_json::to_vec(names).ok()).ok()??
        }
        5 | 6 => {
            let args: Vec<String> = serde_json::from_slice(request).ok()?;
            if args.len() != (op - 2) as usize {
                return None;
            }
            profile::local_node_share(
                source,
                &args[0],
                &args[1],
                &args[2],
                args.get(3).map(String::as_str),
            )?
            .into_bytes()
        }
        7 => profile::local_policy::prepare_local_policy_wire(source, request).into_bytes(),
        8 => {
            let [info, hours]: [Vec<String>; 2] = serde_json::from_slice(request).ok()?;
            let info: Vec<_> = info.iter().map(String::as_str).collect();
            let hours: Vec<_> = hours.iter().map(String::as_str).collect();
            let metadata =
                lxseek_rust_profile_stage::clean_subscription_metadata(&info, &hours).ok()?;
            serde_json::to_vec(&[metadata.user_info(), metadata.interval()]).ok()?
        }
        // Private framed import. Previous 1/2 callers retain their raw/null
        // contract. Only fixed DNS diagnostics leave a failed parser.
        9 | 10 => {
            let origin = if op == 9 {
                profile::Origin::LocalFile
            } else {
                profile::Origin::Fetched
            };
            match profile::normalize_primary_bytes(source, origin) {
                Ok(mut primary) => {
                    primary.insert(0, 0);
                    primary
                }
                Err(error) => {
                    let code = if error.code() == "dns_options" {
                        error.diagnostic_code()
                    } else {
                        "format"
                    };
                    let mut receipt = Vec::with_capacity(code.len() + 1);
                    receipt.push(1);
                    receipt.extend_from_slice(code.as_bytes());
                    receipt
                }
            }
        }
        _ => return None,
    };
    (result.len() <= MAX_RESULT).then_some(result)
}

#[no_mangle]
pub extern "system" fn Java_io_github_madeye_meow_core_MeowCore_nativeProfile(
    env: JNIEnv,
    _object: JObject,
    op: jint,
    primary: JByteArray,
    request: JByteArray,
) -> jbyteArray {
    let run = || -> Option<jbyteArray> {
        if env.get_array_length(&primary).ok()? as usize > profile::MAX_BYTES
            || env.get_array_length(&request).ok()? as usize > MAX_REQUEST
        {
            return None;
        }
        let mut source = env.convert_byte_array(&primary).ok()?;
        let mut command = env.convert_byte_array(&request).ok()?;
        let result = execute(op, &source, &command);
        source.fill(0);
        command.fill(0);
        let mut result = result?;
        let output = env.byte_array_from_slice(&result).ok();
        result.fill(0);
        Some(output?.into_raw())
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .ok()
        .flatten()
        .unwrap_or(std::ptr::null_mut())
}
