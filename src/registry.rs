use crate::error::{EgroupError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use url::Url;

pub const FTC_API_BASE_URL: &str = "https://apis.data.go.kr/1130000";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub enum OperationId {
    #[serde(rename = "publicYmListApi")]
    PublicYmList,
    #[serde(rename = "appnGroupSttusListApi")]
    AppnGroupSttusList,
    #[serde(rename = "appnGroupAssetsListApi")]
    AppnGroupAssetsList,
    #[serde(rename = "appnGroupAffiListApi")]
    AppnGroupAffiList,
    #[serde(rename = "affiliationCompSttusListApi")]
    AffiliationCompSttusList,
    #[serde(rename = "financeCompSttusListApi")]
    FinanceCompSttusList,
    #[serde(rename = "executiveCompSttusListApi")]
    ExecutiveCompSttusList,
    #[serde(rename = "stockholderCompSttusListApi")]
    StockholderCompSttusList,
    #[serde(rename = "typeOfBusinessCompSttusListApi")]
    TypeOfBusinessCompSttusList,
    #[serde(rename = "tyAssetsRentDelngDtlsListApi")]
    TyAssetsRentDelngDtlsList,
    #[serde(rename = "grupRotatInvstmntListApi")]
    GrupRotatInvstmntList,
    #[serde(rename = "sllInnerQotaListApi")]
    SllInnerQotaList,
    #[serde(rename = "innerQotaEqltrmCmprUnityListApi")]
    InnerQotaEqltrmCmprUnityList,
    #[serde(rename = "innerQotaEqltrmCmprAssetsListApi")]
    InnerQotaEqltrmCmprAssetsList,
    #[serde(rename = "holdingGenFinCompSttusListApi")]
    HoldingGenFinCompSttusList,
    #[serde(rename = "holdingProgCompStusListApi")]
    HoldingProgCompStusList,
}

impl OperationId {
    pub fn spec(self) -> &'static OperationSpec {
        OPERATIONS
            .iter()
            .find(|op| op.id == self)
            .expect("every OperationId variant is registered in OPERATIONS")
    }

    pub fn as_str(self) -> &'static str {
        self.spec().operation_path
    }
}

impl fmt::Display for OperationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for OperationId {
    type Err = EgroupError;

    fn from_str(s: &str) -> Result<Self> {
        find_operation_by_path(s)
            .map(|spec| spec.id)
            .ok_or_else(|| EgroupError::InvalidInput {
                field: "operation".to_string(),
                reason: format!("unknown operation path '{s}'"),
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    YearMonth,
    Year,
    DateYyyyMmDd,
    UnityGrupCode,
    Jurirno,
    Bizrno,
    JobSeCode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamRule {
    pub name: &'static str,
    pub kind: ParamKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OperationSpec {
    pub id: OperationId,
    pub data_id: &'static str,
    pub service_path: &'static str,
    pub operation_path: &'static str,
    pub service_key_param: &'static str,
    pub root_tag: &'static str,
    pub item_tag: &'static str,
    pub required_params: &'static [ParamRule],
    pub optional_params: &'static [ParamRule],
    pub schedule_note: &'static str,
    pub unit_note: Option<&'static str>,
    pub availability_cutoff: Option<&'static str>,
    pub legacy_name_note: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QueryParams {
    pub page_no: u32,
    pub num_of_rows: u32,
    pub presentn_year: Option<String>,
    pub presentn_ym: Option<String>,
    pub unity_grup_code: Option<String>,
    pub jurirno: Option<String>,
    pub bizrno: Option<String>,
    pub job_se_code: Option<String>,
    pub pd_begin_presentn_ym: Option<String>,
    pub pd_end_presentn_ym: Option<String>,
}

impl Default for QueryParams {
    fn default() -> Self {
        Self {
            page_no: 1,
            num_of_rows: 100,
            presentn_year: None,
            presentn_ym: None,
            unity_grup_code: None,
            jurirno: None,
            bizrno: None,
            job_se_code: None,
            pd_begin_presentn_ym: None,
            pd_end_presentn_ym: None,
        }
    }
}

const RULE_PRESENTN_YEAR_YYYY: ParamRule = ParamRule {
    name: "presentnYear",
    kind: ParamKind::Year,
};
const RULE_PRESENTN_YEAR_YYYYMM: ParamRule = ParamRule {
    name: "presentnYear",
    kind: ParamKind::YearMonth,
};
const RULE_PRESENTN_YM: ParamRule = ParamRule {
    name: "presentnYm",
    kind: ParamKind::YearMonth,
};
const RULE_UNITY_GRUP_CODE: ParamRule = ParamRule {
    name: "unityGrupCode",
    kind: ParamKind::UnityGrupCode,
};
const RULE_JURIRNO: ParamRule = ParamRule {
    name: "jurirno",
    kind: ParamKind::Jurirno,
};
const RULE_BIZRNO: ParamRule = ParamRule {
    name: "bizrno",
    kind: ParamKind::Bizrno,
};
const RULE_JOB_SE_CODE: ParamRule = ParamRule {
    name: "jobSeCode",
    kind: ParamKind::JobSeCode,
};
const RULE_PD_BEGIN: ParamRule = ParamRule {
    name: "pdBeginPresentnYm",
    kind: ParamKind::DateYyyyMmDd,
};
const RULE_PD_END: ParamRule = ParamRule {
    name: "pdEndPresentnYm",
    kind: ParamKind::DateYyyyMmDd,
};

static OPERATIONS: [OperationSpec; 16] = [
    OperationSpec {
        id: OperationId::PublicYmList,
        data_id: "15091910",
        service_path: "publicYmList",
        operation_path: "publicYmListApi",
        service_key_param: "ServiceKey",
        root_tag: "publicYmList",
        item_tag: "publicYm",
        required_params: &[],
        optional_params: &[RULE_JOB_SE_CODE, RULE_PRESENTN_YEAR_YYYY],
        schedule_note: "월 1회 갱신 (조회 가능 공개년월 확인용)",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::AppnGroupSttusList,
        data_id: "15091886",
        service_path: "appnGroupSttusList",
        operation_path: "appnGroupSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "appnGroupSttusList",
        item_tag: "appnGroupSttus",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[],
        schedule_note: "매년 5월 1일 기준",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::AppnGroupAssetsList,
        data_id: "15091890",
        service_path: "appnGroupAssetsList",
        operation_path: "appnGroupAssetsListApi",
        service_key_param: "ServiceKey",
        root_tag: "appnGroupAssetsList",
        item_tag: "appnGroupAssets",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE],
        schedule_note: "매년 5월 1일 기준",
        unit_note: Some("단위: 10억원 (콤마 포함 원문 문자열 보존)"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::AppnGroupAffiList,
        data_id: "15091891",
        service_path: "appnGroupAffiList",
        operation_path: "appnGroupAffiListApi",
        service_key_param: "ServiceKey",
        root_tag: "appnGroupAffiList",
        item_tag: "appnGroupAffi",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE],
        schedule_note: "매년 5월 1일 기준",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::AffiliationCompSttusList,
        data_id: "15091894",
        service_path: "affiliationCompSttusList",
        operation_path: "affiliationCompSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "affiliationCompSttusList",
        item_tag: "affiliationCompSttus",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE, RULE_JURIRNO, RULE_BIZRNO],
        schedule_note: "매년 5월 1일 기준",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::FinanceCompSttusList,
        data_id: "15091895",
        service_path: "financeCompSttusList",
        operation_path: "financeCompSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "financeCompSttusList",
        item_tag: "financeCompSttus",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE, RULE_JURIRNO, RULE_BIZRNO],
        schedule_note: "매년 5월 1일 기준",
        unit_note: Some("Swagger 단위 미명시(통상 백만원 관행; 원문 문자열 보존)"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::ExecutiveCompSttusList,
        data_id: "15091898",
        service_path: "executiveCompSttusList",
        operation_path: "executiveCompSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "executiveCompSttusList",
        item_tag: "executiveCompSttus",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE, RULE_JURIRNO, RULE_BIZRNO],
        schedule_note: "매년 5월 1일 기준",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::StockholderCompSttusList,
        data_id: "15091900",
        service_path: "stockholderCompSttusList",
        operation_path: "stockholderCompSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "stockholderCompSttusList",
        item_tag: "stockholderCompSttus",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE, RULE_JURIRNO, RULE_BIZRNO],
        schedule_note: "매년 5월 1일 기준",
        unit_note: Some("지분율(%) 및 주식수(주) 원문 문자열 보존"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::TypeOfBusinessCompSttusList,
        data_id: "15091902",
        service_path: "typeOfBusinessCompSttusList",
        operation_path: "typeOfBusinessCompSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "typeOfBusinessCompSttusList",
        item_tag: "typeOfBusinessCompSttus",
        required_params: &[RULE_PRESENTN_YEAR_YYYYMM],
        optional_params: &[RULE_UNITY_GRUP_CODE, RULE_JURIRNO, RULE_BIZRNO],
        schedule_note: "매년 8~9월 기준 (2023년까지만 자료 제공)",
        unit_note: None,
        availability_cutoff: Some("202305"),
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::TyAssetsRentDelngDtlsList,
        data_id: "15093659",
        service_path: "tyAssetsRentDelngDtlsList",
        operation_path: "tyAssetsRentDelngDtlsListApi",
        service_key_param: "serviceKey",
        root_tag: "tyAssetsRentDelngDtlsList",
        item_tag: "tyAssetsRentDelngDtls",
        required_params: &[],
        optional_params: &[
            RULE_PD_BEGIN,
            RULE_PD_END,
            RULE_UNITY_GRUP_CODE,
            RULE_BIZRNO,
            RULE_JURIRNO,
        ],
        schedule_note: "매월 초 10일 이내 갱신",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: Some(
            "레거시 URL 명칭(tyAssetsRentDelngDtlsList)과 실제 내용(대규모기업집단 계열 편입/제외/유예 변경내역) 불일치",
        ),
    },
    OperationSpec {
        id: OperationId::GrupRotatInvstmntList,
        data_id: "15093661",
        service_path: "grupRotatInvstmntList",
        operation_path: "grupRotatInvstmntListApi",
        service_key_param: "serviceKey",
        root_tag: "grupRotatInvstmntList",
        item_tag: "grupRotatInvstmnt",
        required_params: &[RULE_PRESENTN_YM],
        optional_params: &[],
        schedule_note: "매년 8~9월 기준",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::SllInnerQotaList,
        data_id: "15093663",
        service_path: "sllInnerQotaList",
        operation_path: "sllInnerQotaListApi",
        service_key_param: "serviceKey",
        root_tag: "sllInnerQotaList",
        item_tag: "sllInnerQota",
        required_params: &[RULE_PRESENTN_YM],
        optional_params: &[],
        schedule_note: "매년 8~9월 기준",
        unit_note: Some("단위: 백만원 (콤마 포함 원문 문자열 보존)"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::InnerQotaEqltrmCmprUnityList,
        data_id: "15093666",
        service_path: "innerQotaEqltrmCmprList",
        operation_path: "innerQotaEqltrmCmprUnityListApi",
        service_key_param: "serviceKey",
        root_tag: "innerQotaEqltrmCmprUnityList",
        item_tag: "innerQotaEqltrmCmprUnity",
        required_params: &[RULE_UNITY_GRUP_CODE],
        optional_params: &[],
        schedule_note: "매년 8~9월 기준 (URL 예외 #2a)",
        unit_note: Some("단위: 백만원 (URL 예외 #2a; 콤마 포함 원문 문자열 보존)"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::InnerQotaEqltrmCmprAssetsList,
        data_id: "15093666",
        service_path: "innerQotaEqltrmCmprList",
        operation_path: "innerQotaEqltrmCmprAssetsListApi",
        service_key_param: "serviceKey",
        root_tag: "innerQotaEqltrmCmprAssetsList",
        item_tag: "innerQotaEqltrmCmprAssets",
        required_params: &[RULE_PRESENTN_YM],
        optional_params: &[],
        schedule_note: "매년 8~9월 기준 (URL 예외 #2b)",
        unit_note: Some("단위: 백만원 (URL 예외 #2b; 콤마 포함 원문 문자열 보존)"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::HoldingGenFinCompSttusList,
        data_id: "15091905",
        service_path: "holdingGenFinCompSttusList",
        operation_path: "holdingGenFinCompSttusListApi",
        service_key_param: "ServiceKey",
        root_tag: "holdingGenFinCompSttusList",
        item_tag: "holdingGenFinCompSttus",
        required_params: &[RULE_PRESENTN_YM],
        optional_params: &[],
        schedule_note: "매년 6월(1차), 12월(2차) 기준",
        unit_note: Some("Swagger 단위 미명시(통상 백만원 관행; 원문 문자열 보존)"),
        availability_cutoff: None,
        legacy_name_note: None,
    },
    OperationSpec {
        id: OperationId::HoldingProgCompStusList,
        data_id: "15091909",
        service_path: "holdingProgCompSttusList",
        operation_path: "holdingProgCompStusListApi",
        service_key_param: "serviceKey",
        root_tag: "holdingProgCompSttusList",
        item_tag: "holdingProgCompSttus",
        required_params: &[RULE_PRESENTN_YM],
        optional_params: &[RULE_JURIRNO, RULE_BIZRNO],
        schedule_note: "매년 6월(1차), 12월(2차) 기준 (URL 예외 #1: operation path 단수 t Stus)",
        unit_note: None,
        availability_cutoff: None,
        legacy_name_note: None,
    },
];

pub fn all_operations() -> &'static [OperationSpec] {
    &OPERATIONS
}

pub fn find_operation_by_path(op_path: &str) -> Option<&'static OperationSpec> {
    OPERATIONS.iter().find(|op| op.operation_path == op_path)
}

pub fn build_endpoint_url(base_url: &Url, spec: &OperationSpec) -> Result<Url> {
    let mut url = base_url.clone();
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| EgroupError::InvalidInput {
                field: "base_url".to_string(),
                reason: "base URL cannot have path segments".to_string(),
            })?;
        segments.pop_if_empty();
        segments.push(spec.service_path);
        segments.push(spec.operation_path);
    }
    Ok(url)
}

pub fn build_query_params(
    spec: &OperationSpec,
    query: &QueryParams,
) -> Result<Vec<(&'static str, String)>> {
    if query.page_no < 1 {
        return Err(EgroupError::InvalidInput {
            field: "pageNo".to_string(),
            reason: "must be >= 1".to_string(),
        });
    }
    if query.num_of_rows < 1 || query.num_of_rows > 1000 {
        return Err(EgroupError::InvalidInput {
            field: "numOfRows".to_string(),
            reason: "must be between 1 and 1000".to_string(),
        });
    }

    let provided: [(&'static str, Option<&str>); 8] = [
        ("presentnYear", query.presentn_year.as_deref()),
        ("presentnYm", query.presentn_ym.as_deref()),
        ("unityGrupCode", query.unity_grup_code.as_deref()),
        ("jurirno", query.jurirno.as_deref()),
        ("bizrno", query.bizrno.as_deref()),
        ("jobSeCode", query.job_se_code.as_deref()),
        ("pdBeginPresentnYm", query.pd_begin_presentn_ym.as_deref()),
        ("pdEndPresentnYm", query.pd_end_presentn_ym.as_deref()),
    ];

    for (name, val) in provided {
        if val.is_some() && find_rule(spec, name).is_none() {
            return Err(EgroupError::InvalidInput {
                field: name.to_string(),
                reason: format!(
                    "parameter '{name}' is not supported by '{}'",
                    spec.operation_path
                ),
            });
        }
    }

    let mut params = Vec::with_capacity(6);
    params.push(("pageNo", query.page_no.to_string()));
    params.push(("numOfRows", query.num_of_rows.to_string()));

    for rule in spec.required_params {
        let Some(raw) = lookup_provided(&provided, rule.name) else {
            return Err(EgroupError::InvalidInput {
                field: rule.name.to_string(),
                reason: "required parameter is missing".to_string(),
            });
        };
        let normalized = validate_param_value(rule.name, rule.kind, raw)?;
        params.push((rule.name, normalized));
    }

    let mut pd_begin: Option<String> = None;
    let mut pd_end: Option<String> = None;

    for rule in spec.optional_params {
        if let Some(raw) = lookup_provided(&provided, rule.name) {
            let normalized = validate_param_value(rule.name, rule.kind, raw)?;
            if rule.name == "pdBeginPresentnYm" {
                pd_begin = Some(normalized.clone());
            } else if rule.name == "pdEndPresentnYm" {
                pd_end = Some(normalized.clone());
            }
            params.push((rule.name, normalized));
        }
    }

    if let (Some(begin), Some(end)) = (pd_begin, pd_end)
        && begin > end
    {
        return Err(EgroupError::InvalidInput {
            field: "pdBeginPresentnYm".to_string(),
            reason: "must be <= pdEndPresentnYm".to_string(),
        });
    }

    Ok(params)
}

fn find_rule(spec: &OperationSpec, name: &str) -> Option<&'static ParamRule> {
    spec.required_params
        .iter()
        .chain(spec.optional_params.iter())
        .find(|r| r.name == name)
}

fn lookup_provided<'a>(
    provided: &[(&'static str, Option<&'a str>)],
    name: &str,
) -> Option<&'a str> {
    provided
        .iter()
        .find(|(k, _)| *k == name)
        .and_then(|(_, v)| *v)
}

fn validate_param_value(field: &str, kind: ParamKind, raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    match kind {
        ParamKind::YearMonth => {
            if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid_input(field, "must be 6-digit YYYYMM"));
            }
            let year: u32 = trimmed[..4]
                .parse()
                .map_err(|_| invalid_input(field, "invalid year in YYYYMM"))?;
            let month: u32 = trimmed[4..6]
                .parse()
                .map_err(|_| invalid_input(field, "invalid month in YYYYMM"))?;
            if !(1900..=2100).contains(&year) || !(1..=12).contains(&month) {
                return Err(invalid_input(
                    field,
                    "year must be 1900..=2100 and month must be 01..=12",
                ));
            }
            Ok(trimmed.to_string())
        }
        ParamKind::Year => {
            if trimmed.len() != 4 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid_input(field, "must be 4-digit YYYY"));
            }
            let year: u32 = trimmed
                .parse()
                .map_err(|_| invalid_input(field, "invalid YYYY year"))?;
            if !(1900..=2100).contains(&year) {
                return Err(invalid_input(field, "year must be 1900..=2100"));
            }
            Ok(trimmed.to_string())
        }
        ParamKind::DateYyyyMmDd => {
            if trimmed.len() != 8 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid_input(field, "must be 8-digit YYYYMMDD"));
            }
            let year: u32 = trimmed[..4]
                .parse()
                .map_err(|_| invalid_input(field, "invalid year in YYYYMMDD"))?;
            let month: u32 = trimmed[4..6]
                .parse()
                .map_err(|_| invalid_input(field, "invalid month in YYYYMMDD"))?;
            let day: u32 = trimmed[6..8]
                .parse()
                .map_err(|_| invalid_input(field, "invalid day in YYYYMMDD"))?;
            if !(1900..=2100).contains(&year) || !(1..=12).contains(&month) {
                return Err(invalid_input(
                    field,
                    "year must be 1900..=2100 and month must be 01..=12",
                ));
            }
            let max_day = days_in_month(year, month);
            if day < 1 || day > max_day {
                return Err(invalid_input(
                    field,
                    &format!("day must be 01..={max_day:02} for {year:04}-{month:02}"),
                ));
            }
            Ok(trimmed.to_string())
        }
        ParamKind::UnityGrupCode => {
            if trimmed.len() != 8 || !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(invalid_input(
                    field,
                    "must be 8 ASCII alphanumeric characters",
                ));
            }
            Ok(trimmed.to_string())
        }
        ParamKind::Jurirno => normalize_ascii_digits_with_hyphens(field, trimmed, 13),
        ParamKind::Bizrno => normalize_ascii_digits_with_hyphens(field, trimmed, 10),
        ParamKind::JobSeCode => {
            if trimmed == "0001" || trimmed == "0003" {
                Ok(trimmed.to_string())
            } else {
                Err(invalid_input(field, "must be '0001' or '0003'"))
            }
        }
    }
}

fn normalize_ascii_digits_with_hyphens(
    field: &str,
    trimmed: &str,
    expected_len: usize,
) -> Result<String> {
    let mut digits = String::with_capacity(expected_len);
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
            continue;
        }
        if ch == '-' || ch == ' ' {
            continue;
        }
        return Err(invalid_input(
            field,
            &format!("contains non-digit character; expected {expected_len} ASCII digits"),
        ));
    }
    if digits.len() != expected_len {
        return Err(invalid_input(
            field,
            &format!("must contain exactly {expected_len} digits"),
        ));
    }
    Ok(digits)
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let is_leap =
                (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
            if is_leap { 29 } else { 28 }
        }
        _ => 0,
    }
}

fn invalid_input(field: &str, reason: &str) -> EgroupError {
    EgroupError::InvalidInput {
        field: field.to_string(),
        reason: reason.to_string(),
    }
}
