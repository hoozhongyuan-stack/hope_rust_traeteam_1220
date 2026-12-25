use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

pub const ORG_ADMIN_ROLE_ID: Uuid = Uuid::from_u128(0x0190_0000_0000_7000_8000_0000_0000_0001);

#[derive(Debug, Clone)]
pub struct BootstrapParams {
    pub instance_key: String,
    pub entity_code: String,
    pub entity_name: String,
    pub site_code: String,
    pub site_name: String,
    pub company: String,
    pub admin_login: String,
    pub admin_password_hash: String,
    pub admin_name: String,
    pub admin_staff_no: String,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct BootstrapResult {
    pub entity_id: Uuid,
    pub site_id: Uuid,
    pub dept_id: Uuid,
    pub position_id: Uuid,
    pub employee_id: Uuid,
    pub account_id: Uuid,
    pub binding_id: Uuid,
}

async fn ensure_entity(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    name: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>("SELECT id FROM sys_entity WHERE code = $1")
        .bind(code)
        .fetch_optional(&mut **tx)
        .await?
    {
        return Ok(id);
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO sys_entity (code, name, billing, active, created_at, updated_at) VALUES ($1, $2, '{}'::jsonb, true, $3, $3) RETURNING id",
    )
    .bind(code)
    .bind(name)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

async fn ensure_site(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    name: &str,
    company: &str,
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    if let Some(id) = sqlx::query_scalar::<_, Uuid>("SELECT id FROM cms_site WHERE code = $1")
        .bind(code)
        .fetch_optional(&mut **tx)
        .await?
    {
        return Ok(id);
    }
    let id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO cms_site (code, name, company, status, created_at, updated_at)
        VALUES ($1, $2, $3, 'draft', $4, $4)
        RETURNING id
        "#,
    )
    .bind(code)
    .bind(name)
    .bind(company)
    .bind(now)
    .fetch_one(&mut **tx)
    .await?;
    Ok(id)
}

/// 初始化首位管理员：主体、站点、根部门、岗位、员工、有效账号与组织管理员绑定。
/// 幂等：重复执行按唯一业务键返回既有记录，不覆盖已有业务资料。
pub async fn bootstrap_admin(
    pool: &PgPool,
    p: &BootstrapParams,
) -> Result<BootstrapResult, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let entity_id = ensure_entity(&mut tx, &p.entity_code, &p.entity_name, p.now).await?;
    let site_id = ensure_site(&mut tx, &p.site_code, &p.site_name, &p.company, p.now).await?;

    let dept_code = format!("HQ-{}", p.entity_code);
    let dept_id: Uuid = match sqlx::query_scalar::<_, Uuid>("SELECT id FROM org_dept WHERE code = $1")
        .bind(&dept_code)
        .fetch_optional(&mut *tx)
        .await?
    {
        Some(id) => id,
        None => {
            sqlx::query_scalar(
                r#"
                INSERT INTO org_dept (code, name, entity_id, sort, state, effective_at, created_at, updated_at)
                VALUES ($1, '总部', $2, 0, 'active', $3, $3, $3)
                RETURNING id
                "#,
            )
            .bind(&dept_code)
            .bind(entity_id)
            .bind(p.now)
            .fetch_one(&mut *tx)
            .await?
        }
    };

    let position_id: Uuid = match sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM org_position WHERE code = 'ADMIN'",
    )
    .fetch_optional(&mut *tx)
    .await?
    {
        Some(id) => id,
        None => {
            sqlx::query_scalar(
                "INSERT INTO org_position (code, name, duty, active, created_at, updated_at) VALUES ('ADMIN', '系统管理员', '企业初始化与平台管理', true, $1, $1) RETURNING id",
            )
            .bind(p.now)
            .fetch_one(&mut *tx)
            .await?
        }
    };

    let employee_id: Uuid =
        match sqlx::query_scalar::<_, Uuid>("SELECT id FROM org_employee WHERE staff_no = $1")
            .bind(&p.admin_staff_no)
            .fetch_optional(&mut *tx)
            .await?
        {
            Some(id) => id,
            None => {
                sqlx::query_scalar(
                    r#"
                INSERT INTO org_employee (staff_no, name, hired_on, state, created_at, updated_at)
                VALUES ($1, $2, CURRENT_DATE, 'active', $3, $3)
                RETURNING id
                "#,
                )
                .bind(&p.admin_staff_no)
                .bind(&p.admin_name)
                .bind(p.now)
                .fetch_one(&mut *tx)
                .await?
            }
        };

    let has_primary: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM org_assignment WHERE employee_id = $1 AND primary_job AND ends_at IS NULL)",
    )
    .bind(employee_id)
    .fetch_one(&mut *tx)
    .await?;
    if !has_primary {
        sqlx::query(
            r#"
            INSERT INTO org_assignment (employee_id, dept_id, position_id, primary_job, starts_at, created_at, updated_at)
            VALUES ($1, $2, $3, true, $4, $4, $4)
            "#,
        )
        .bind(employee_id)
        .bind(dept_id)
        .bind(position_id)
        .bind(p.now)
        .execute(&mut *tx)
        .await?;
    }

    let account_id: Uuid = match sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM iam_account WHERE realm = 'staff' AND login = $1",
    )
    .bind(&p.admin_login)
    .fetch_optional(&mut *tx)
    .await?
    {
        Some(id) => id,
        None => {
            sqlx::query_scalar(
                r#"
                INSERT INTO iam_account (realm, login, employee_id, pwd_hash, state, created_at, updated_at)
                VALUES ('staff', $1, $2, $3, 'active', $4, $4)
                RETURNING id
                "#,
            )
            .bind(&p.admin_login)
            .bind(employee_id)
            .bind(&p.admin_password_hash)
            .bind(p.now)
            .fetch_one(&mut *tx)
            .await?
        }
    };

    let binding_id: Uuid = match sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM iam_binding WHERE account_id = $1 AND role_id = $2 AND revoked_at IS NULL",
    )
    .bind(account_id)
    .bind(ORG_ADMIN_ROLE_ID)
    .fetch_optional(&mut *tx)
    .await?
    {
        Some(id) => id,
        None => {
            sqlx::query_scalar(
                r#"
                INSERT INTO iam_binding (account_id, role_id, starts_at, granted_by, created_at, updated_at)
                VALUES ($1, $2, $3, $1, $3, $3)
                RETURNING id
                "#,
            )
            .bind(account_id)
            .bind(ORG_ADMIN_ROLE_ID)
            .bind(p.now)
            .fetch_one(&mut *tx)
            .await?
        }
    };

    tx.commit().await?;
    Ok(BootstrapResult {
        entity_id,
        site_id,
        dept_id,
        position_id,
        employee_id,
        account_id,
        binding_id,
    })
}
