// Migration script to upload Jewl_Annex / annex_go_api test data into AnnexPrime test database (annexprime_dev)
const fs = require('fs');
const path = require('path');

const uri = "mongodb://127.0.0.1:27017/?replicaSet=rs0&directConnection=true";
const dbDev = db.getSiblingDB('annexprime_dev');
const dbLegacy = db.getSiblingDB('jewl_ams');

const TID = "8b95ecfb-44c6-4bfa-8576-ea48cd42e837"; // Shreeji Silver tenant ID
const USER_ID = "65746e16-c4f3-4df5-9f34-fc1f45248e59"; // Yash Korat user ID

const TEST_DIR = "f:/Annex Prime/test";

// Safe NumberLong helper
function toLong(val) {
  if (val === undefined || val === null || isNaN(val)) return NumberLong("0");
  return NumberLong(String(Math.round(val)));
}
const TIN_TO_STATE = {
  "01": "Jammu and Kashmir",
  "02": "Himachal Pradesh",
  "03": "Punjab",
  "04": "Chandigarh",
  "05": "Uttarakhand",
  "06": "Haryana",
  "07": "Delhi",
  "08": "Rajasthan",
  "09": "Uttar Pradesh",
  "10": "Bihar",
  "11": "Sikkim",
  "12": "Arunachal Pradesh",
  "13": "Nagaland",
  "14": "Manipur",
  "15": "Mizoram",
  "16": "Tripura",
  "17": "Meghalaya",
  "18": "Assam",
  "19": "West Bengal",
  "20": "Jharkhand",
  "21": "Odisha",
  "22": "Chhattisgarh",
  "23": "Madhya Pradesh",
  "24": "Gujarat",
  "25": "Daman and Diu",
  "26": "Dadra and Nagar Haveli",
  "27": "Maharashtra",
  "29": "Karnataka",
  "30": "Goa",
  "31": "Lakshadweep",
  "32": "Kerala",
  "33": "Tamil Nadu",
  "34": "Puducherry",
  "35": "Andaman and Nicobar Islands",
  "36": "Telangana",
  "37": "Andhra Pradesh"
};

// Category mapping from jewl_ams
const catMap = {
  "67c039d68f08b348109319bd": "Lakki",
  "67c1398ca4527377178e2195": "Kadali",
  "67c151f3c0595a4bf1c22a7d": "Payal",
  "67c15655c0595a4bf1c22a80": "Juda Kandora",
  "67c161c1ec1144d4efd806e4": "Hooks",
  "67c1a08b83422325dcc924ac": "Panja",
  "67cef8afcf47dba681f42281": "Chain",
  "67e41b09e8e4240eb1d625df": "Other",
  "67e671cd93e62cd7e18123b9": "Raw Material",
  "67ee113d5915e67adc277a67": "Bracelet"
};

print("Starting test data upload for Shreeji Silver (tid: " + TID + ")...");

// 1. Upload Customers
const customersRaw = JSON.parse(fs.readFileSync(path.join(TEST_DIR, 'jewl_ams.annex_inc_customers.json'), 'utf8'));
print("Loaded " + customersRaw.length + " customers from JSON.");

const customerDocs = [];
for (const c of customersRaw) {
  const code = "CUS-" + c._id.slice(-8).toUpperCase();
  const name = (c.name || c.b_name || "Customer").trim();
  const busName = (c.b_name || "").trim();
  
  // Extract phones
  const phones = [];
  if (Array.isArray(c.ph)) {
    for (const p of c.ph) {
      if (typeof p === 'object' && p !== null && p.$numberLong) {
        phones.push(String(p.$numberLong));
      } else if (p) {
        phones.push(String(p));
      }
    }
  }

  const stateName = TIN_TO_STATE[c.state] || c.state || "Gujarat";
  const opAmt = Math.round((c.op_bal || 0) * 100);
  const opFs = Math.round((c.op_fine || 0) * 1000);
  const clAmt = Math.round((c.cls_bal || 0) * 100);
  const clFs = Math.round((c.cls_fine || 0) * 1000);
  const crLim = Math.round((c.max_bal || 0) * 100);
  const drLim = Math.round((c.max_fine || 0) * 1000);

  const createdAt = c.cre_at ? new Date(c.cre_at) : new Date();
  const updatedAt = c.upd_at ? new Date(c.upd_at) : new Date();

  const doc = {
    _id: c._id,
    tid: TID,
    code: code,
    name: name,
    bus_n: busName,
    phones: phones,
    addr: c.addr || "",
    city: c.city || "Rajkot",
    state: stateName,
    gstin: c.gstin || "",
    pan: c.pan || "",
    email: c.email || "",
    c: "S",
    cs: ["S"],
    op_amt: toLong(opAmt),
    op_fs: toLong(opFs),
    cl_amt: toLong(clAmt),
    cl_fs: toLong(clFs),
    cr_lim: toLong(crLim),
    dr_lim: toLong(drLim),
    c_at: createdAt,
    u_at: updatedAt,
    status: c.is_act !== false ? "active" : "inactive",
    is_delete: c.is_del === true
  };

  if (opAmt !== 0) {
    doc.op_ax = { "Silver": toLong(opAmt) };
  }
  if (clAmt !== 0) {
    doc.cl_ax = { "Silver": toLong(clAmt) };
  }

  customerDocs.push(doc);
}

// Remove previous records for this tenant and insert
dbDev.customers.deleteMany({ tid: TID });
if (customerDocs.length > 0) {
  dbDev.customers.insertMany(customerDocs);
}
print("Successfully inserted " + customerDocs.length + " customers.");

// 2. Upload Products
const productsRaw = JSON.parse(fs.readFileSync(path.join(TEST_DIR, 'jewl_ams.annex_inc_products.json'), 'utf8'));
print("Loaded " + productsRaw.length + " products from JSON.");

const productDocs = [];
for (const p of productsRaw) {
  const code = "PRD-" + p._id.slice(-8).toUpperCase();
  const category = catMap[p.cat_id] || "Silver";
  const group = p.mark || category || "General";
  const hsn = p.hsn ? String(p.hsn) : "7113";
  const taxBps = (p.tx || 3) * 100;
  const sWst = Math.round((p.sl_w || 0) * 100);
  const pWst = Math.round((p.prs_w || 0) * 100);
  const sRate = Math.round((p.sl_r || 0) * 100);
  const pRate = Math.round((p.prs_r || 0) * 100);
  const minStock = Math.round((p.min_stock || 0) * 1000);

  const createdAt = p.cre_at ? new Date(p.cre_at) : new Date();
  const updatedAt = p.upd_at ? new Date(p.upd_at) : new Date();

  const stocks = [];
  if (Array.isArray(p.itm)) {
    for (const item of p.itm) {
      stocks.push({
        touch: toLong(item.tch * 100),
        wt: toLong(item.wgt * 1000),
        at: updatedAt
      });
    }
  }

  const doc = {
    _id: p._id,
    tid: TID,
    code: code,
    name: (p.name || "Product").trim(),
    c: "S",
    cat: category,
    grp: group,
    hsn: hsn,
    tax: toLong(taxBps),
    s_wst: toLong(sWst),
    p_wst: toLong(pWst),
    s_rate: toLong(sRate),
    p_rate: toLong(pRate),
    min_wt: toLong(minStock),
    stk: stocks,
    imgs: Array.isArray(p.docs) ? p.docs : [],
    notes: p.cmt || "",
    qr: code,
    c_at: createdAt,
    u_at: updatedAt,
    is_delete: p.is_del === true
  };

  productDocs.push(doc);
}

dbDev.products.deleteMany({ tid: TID });
if (productDocs.length > 0) {
  dbDev.products.insertMany(productDocs);
}
print("Successfully inserted " + productDocs.length + " products.");

// 3. Upload Estimates & Invoices
const estimatesRaw = JSON.parse(fs.readFileSync(path.join(TEST_DIR, 'jewl_ams.annex_inc_estimate_invoice.json'), 'utf8'));
print("Loaded " + estimatesRaw.length + " estimate invoices from JSON.");

const typeMap = {
  "S": "sales",
  "P": "purchase",
  "SR": "sales_return",
  "PR": "purchase_return"
};

const invoiceDocs = [];
const estimateDocs = [];

for (const inv of estimatesRaw) {
  const invCode = "INV-" + inv._id.slice(-8).toUpperCase();
  const estCode = "EST-" + inv._id.slice(-8).toUpperCase();
  const invType = typeMap[inv.t] || "sales";
  const dateStr = inv.date || "2025-03-07";
  const createdAt = inv.cre_at ? new Date(inv.cre_at) : new Date();
  const updatedAt = inv.upd_at ? new Date(inv.upd_at) : new Date();

  const lines = [];
  let totalNetMg = 0;
  let totalGrossMg = 0;
  let totalFineMg = 0;
  let totalAmtPaise = 0;

  if (Array.isArray(inv.itm)) {
    for (const item of inv.itm) {
      const touchBps = Math.round((item.tch || 0) * 100);
      const wstBps = Math.round((item.wst || 0) * 100);
      const grossMg = Math.round((item.wgt || 0) * 1000);
      const netMg = Math.round((item.net_wgt || item.wgt || 0) * 1000);
      const fineMg = Math.round((item.f || 0) * 1000);
      const ratePaise = Math.round((item.r || 0) * 100);
      const amtPaise = Math.round((item.amt || 0) * 100);

      const bags = [];
      let bagCount = 0;
      let bagWeightMg = 0;
      if (Array.isArray(item.bags)) {
        for (const b of item.bags) {
          const count = b.b || 0;
          const wtMg = Math.round((b.b_wgt || 0) * 1000);
          bags.push({ cnt: toLong(count), bag_wt: toLong(wtMg) });
          bagCount += count;
          bagWeightMg += (count * wtMg);
        }
      }

      totalNetMg += netMg;
      totalGrossMg += grossMg;
      totalFineMg += fineMg;
      totalAmtPaise += amtPaise;

      lines.push({
        pro_id: item.id || "",
        c: "S",
        touch: toLong(touchBps),
        wst: toLong(wstBps),
        wt: toLong(grossMg),
        net: toLong(netMg),
        fine: toLong(fineMg),
        rate_t: "weight",
        rate: toLong(ratePaise),
        amt: toLong(amtPaise),
        bags: bags,
        bag_c: toLong(bagCount),
        bag_wt: toLong(bagWeightMg)
      });
    }
  }

  const finalFineMg = Math.round((inv.f || 0) * 1000) || totalFineMg;
  const finalAmtPaise = Math.round((inv.amt || 0) * 100) || totalAmtPaise;
  const finalGrossMg = Math.round((inv.gr_wgt || 0) * 1000) || totalGrossMg;

  const invDoc = {
    _id: inv._id,
    tid: TID,
    code: invCode,
    cus_id: inv.cst_name || "",
    c: "S",
    type: invType,
    status: "issued",
    date: dateStr,
    no_tax: true,
    lines: lines,
    wt: toLong(finalGrossMg),
    net: toLong(totalNetMg),
    fine: toLong(finalFineMg),
    amt: toLong(finalAmtPaise),
    notes: inv.cmt || "",
    c_at: createdAt,
    u_at: updatedAt,
    is_delete: inv.is_del === true
  };
  invoiceDocs.push(invDoc);

  // Corresponding estimate record
  const estDoc = {
    _id: "est-" + inv._id,
    tid: TID,
    code: estCode,
    cus_id: inv.cst_name || "",
    c: "S",
    type: "sales",
    status: "converted",
    conv_id: inv._id,
    date: dateStr,
    no_tax: true,
    lines: lines,
    wt: toLong(finalGrossMg),
    net: toLong(totalNetMg),
    fine: toLong(finalFineMg),
    amt: toLong(finalAmtPaise),
    notes: inv.cmt || "",
    c_at: createdAt,
    u_at: updatedAt,
    is_delete: inv.is_del === true
  };
  estimateDocs.push(estDoc);
}

dbDev.invoices.deleteMany({ tid: TID });
if (invoiceDocs.length > 0) {
  dbDev.invoices.insertMany(invoiceDocs);
}
print("Successfully inserted " + invoiceDocs.length + " invoices.");

dbDev.estimates.deleteMany({ tid: TID });
if (estimateDocs.length > 0) {
  dbDev.estimates.insertMany(estimateDocs);
}
print("Successfully inserted " + estimateDocs.length + " estimates.");

// 4. Upload Payments
const paymentsRaw = JSON.parse(fs.readFileSync(path.join(TEST_DIR, 'jewl_ams.annex_inc_payment.json'), 'utf8'));
print("Loaded " + paymentsRaw.length + " payments from JSON.");

const paymentDocs = [];
for (const p of paymentsRaw) {
  const code = "PAY-" + p._id.slice(-8).toUpperCase();
  const dir = (p.t === "O" ? "paid" : "received");
  const dateStr = p.date || "2025-03-08";
  const createdAt = p.cre_at ? new Date(p.cre_at) : new Date();
  const updatedAt = p.upd_at ? new Date(p.upd_at) : new Date();

  const parts = [];
  let totalFineMg = 0;
  let totalAmtPaise = 0;

  if (Array.isArray(p.itm)) {
    for (const item of p.itm) {
      if (item.comm || item.f) {
        const wtMg = Math.round((item.wgt || 0) * 1000);
        const touchBps = Math.round((item.tch || 0) * 100);
        const fineMg = Math.round((item.f || 0) * 1000);
        const ratePaise = Math.round((item.r || 0) * 100);
        const amtPaise = Math.round((item.amt || 0) * 100);

        totalFineMg += fineMg;
        totalAmtPaise += amtPaise;

        parts.push({
          mode: "fine",
          wt: toLong(wtMg),
          touch: toLong(touchBps),
          fine: toLong(fineMg),
          rate: toLong(ratePaise),
          amt: toLong(amtPaise)
        });
      } else {
        const amtPaise = Math.round((item.amt || 0) * 100);
        totalAmtPaise += amtPaise;
        const method = item.m === "C" ? "Cash" : (item.m || "Cash");
        parts.push({
          mode: "cash",
          method: method,
          amt: toLong(amtPaise)
        });
      }
    }
  }

  const finalFineMg = Math.round((p.f || 0) * 1000) || totalFineMg;
  const finalAmtPaise = Math.round((p.amt || 0) * 100) || totalAmtPaise;

  const doc = {
    _id: p._id,
    tid: TID,
    code: code,
    cus_id: p.cst_name || "",
    c: "S",
    dir: dir,
    status: "completed",
    date: dateStr,
    parts: parts,
    fine: toLong(finalFineMg),
    amt: toLong(finalAmtPaise),
    notes: p.cmt || "",
    c_at: createdAt,
    u_at: updatedAt,
    is_delete: p.is_del === true
  };
  paymentDocs.push(doc);
}

dbDev.payments.deleteMany({ tid: TID });
if (paymentDocs.length > 0) {
  dbDev.payments.insertMany(paymentDocs);
}
print("Successfully inserted " + paymentDocs.length + " payments.");

// 5. Update Company Settings for Shreeji Silver
dbDev.companies.updateOne(
  { _id: TID },
  {
    $set: {
      b_type: "Wholesaler",
      cur: "INR",
      set: {
        c: "S",
        w_dec: 3,
        one_c: false,
        low_ml: false,
        metals: [
          { name: "Silver", type: "precious", unit: "g", w_dec: 3 },
          { name: "Gold", type: "precious", unit: "g", w_dec: 3 }
        ]
      }
    }
  }
);
print("Updated Shreeji Silver company settings to default Silver (c: 'S').");

print("\n=== UPLOAD SUMMARY ===");
print("Customers in annexprime_dev: " + dbDev.customers.countDocuments({ tid: TID }));
print("Products in annexprime_dev:  " + dbDev.products.countDocuments({ tid: TID }));
print("Invoices in annexprime_dev:  " + dbDev.invoices.countDocuments({ tid: TID }));
print("Estimates in annexprime_dev: " + dbDev.estimates.countDocuments({ tid: TID }));
print("Payments in annexprime_dev:  " + dbDev.payments.countDocuments({ tid: TID }));
print("=======================");
